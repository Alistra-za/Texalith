//! `texalith cubemap <INPUT>` subcommand.
use super::args::{CubemapArgs, SourceTypeArg};
use super::{
    emit_json, finite_clamped, out_dir_for, print_outcome, write_outputs, CliError, KeptFile,
    EXIT_OK, EXIT_REFUSED,
};
use crate::cube::files::{self, cube_png, FACE_KEYS};
use crate::cube::import::fits;
use crate::cube::open;
use crate::cube::worker::{self, Cache, Job};
use crate::cube::{default_softness, Flip, Ground, Settings, SourceType};
use crate::export::{free_name, Planned};
use crate::from_normal::files::Source;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Serialize)]
struct CubemapReport {
    command: &'static str,
    inputs: Vec<String>,
    source_type: &'static str,
    face_size: u32,
    written: Vec<String>,
    unchanged: Vec<String>,
    kept: Vec<KeptFile>,
    dry_run: bool,
}

fn parse_rgb(s: &str, flag: &str) -> Result<[u8; 3], CliError> {
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return Err(CliError::Usage(format!(
            "{flag} expects R,G,B (0..=255), got '{s}'"
        )));
    }
    let parse = |p: &str| {
        p.parse::<u8>()
            .map_err(|_| CliError::Usage(format!("bad channel '{p}' in {flag}")))
    };
    Ok([parse(parts[0])?, parse(parts[1])?, parse(parts[2])?])
}

fn parse_fix_face(spec: &str) -> Result<(usize, u16, Flip), CliError> {
    let parts: Vec<&str> = spec.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return Err(CliError::Usage(format!(
            "invalid --fix-face '{spec}': expected face:turn[:flip]"
        )));
    }
    let idx = FACE_KEYS
        .iter()
        .position(|k| parts[0].eq_ignore_ascii_case(k))
        .ok_or_else(|| CliError::Usage(format!("unknown face '{}' in --fix-face", parts[0])))?;
    let turn: u16 = parts[1]
        .parse()
        .map_err(|_| CliError::Usage(format!("bad turn '{}' in --fix-face", parts[1])))?;
    if !matches!(turn, 0 | 90 | 180 | 270) {
        return Err(CliError::Usage(format!(
            "--fix-face turn must be 0, 90, 180 or 270, got {turn}"
        )));
    }
    let flip = match parts
        .get(2)
        .copied()
        .unwrap_or("none")
        .to_ascii_lowercase()
        .as_str()
    {
        "none" => Flip::None,
        "lr" | "left-right" => Flip::LeftRight,
        "tb" | "top-bottom" => Flip::TopBottom,
        other => {
            return Err(CliError::Usage(format!(
                "unknown flip '{other}' in --fix-face (expected none, lr or tb)"
            )))
        }
    };
    Ok((idx, turn, flip))
}

fn source_type_str(t: SourceType) -> &'static str {
    match t {
        SourceType::Panorama => "panorama",
        SourceType::HCross => "h-cross",
        SourceType::VCross => "v-cross",
        SourceType::HStrip => "h-strip",
        SourceType::VStrip => "v-strip",
        SourceType::Faces => "faces",
        SourceType::MirrorBall => "mirror-ball",
        SourceType::Angular => "angular",
        SourceType::Photo => "photo",
    }
}

pub fn run(a: CubemapArgs) -> Result<i32, CliError> {
    let opened = Arc::new(open::open(&a.input).map_err(CliError::Usage)?);
    let source = match a.source_type {
        Some(SourceTypeArg::Panorama) => SourceType::Panorama,
        Some(SourceTypeArg::HCross) => SourceType::HCross,
        Some(SourceTypeArg::VCross) => SourceType::VCross,
        Some(SourceTypeArg::HStrip) => SourceType::HStrip,
        Some(SourceTypeArg::VStrip) => SourceType::VStrip,
        Some(SourceTypeArg::Faces) => SourceType::Faces,
        Some(SourceTypeArg::MirrorBall) => SourceType::MirrorBall,
        Some(SourceTypeArg::Angular) => SourceType::Angular,
        Some(SourceTypeArg::Photo) => SourceType::Photo,
        None => opened.detected.ok_or_else(|| {
            CliError::Usage(
                "Could not detect --source-type (pass it explicitly for square images)".into(),
            )
        })?,
    };

    if opened.imgs.len() == 6 && source != SourceType::Faces {
        return Err(CliError::Usage(
            "Six face files require --source-type faces".into(),
        ));
    }
    if source == SourceType::Faces && opened.imgs.len() != 6 {
        return Err(CliError::Usage(
            "--source-type faces requires six face files".into(),
        ));
    }
    if source != SourceType::Faces {
        let img0 = &opened.imgs[0];
        if !fits(source, img0.width, img0.height) {
            return Err(CliError::Usage(format!(
                "{} is {}x{}, which does not fit {}",
                a.input.display(),
                img0.width,
                img0.height,
                source.name()
            )));
        }
    }

    let mut s = Settings {
        source: Some(source),
        softness: finite_clamped(
            a.softness.unwrap_or_else(|| default_softness(Some(source))),
            0.0,
            1.0,
            "--softness",
        )?,
        brightness: finite_clamped(a.brightness.unwrap_or(0.0), -10.0, 10.0, "--brightness")?,
        turn: finite_clamped(a.yaw.unwrap_or(0.0), -180.0, 180.0, "--yaw")?,
        mirror: a.mirror,
        colour: finite_clamped(a.saturation.unwrap_or(1.0), 0.0, 2.0, "--saturation")?,
        horizon: finite_clamped(a.horizon.unwrap_or(0.0), -45.0, 45.0, "--horizon")?,
        turn_bottom: !a.no_turn_bottom,
        ..Settings::default()
    };
    if let Some(side) = a.side {
        if !(4..=2048).contains(&side) || !side.is_power_of_two() {
            return Err(CliError::Usage(format!(
                "--side must be a power of two in 4..=2048, got {side}"
            )));
        }
        s.side = Some(side);
    }
    if a.white_point.is_some() && !a.rolloff {
        return Err(CliError::Usage("--white-point requires --rolloff".into()));
    }
    if a.rolloff {
        s.rolloff = Some(finite_clamped(
            a.white_point.unwrap_or(4.0),
            1.0,
            64.0,
            "--white-point",
        )?);
    }
    if let Some(tint) = &a.tint {
        s.tint = parse_rgb(tint, "--tint")?;
    }
    if let Some(gc) = &a.ground_colour {
        s.ground = Ground::Colour(parse_rgb(gc, "--ground-colour")?);
    } else if a.ground_fill {
        s.ground = Ground::Darken;
    }
    for spec in &a.fix_faces {
        let (idx, turn, flip) = parse_fix_face(spec)?;
        s.face_turn[idx] = turn;
        s.face_flip[idx] = flip;
    }

    let mut cache = Cache::default();
    let job = Job {
        id: 1,
        opened: opened.clone(),
        source,
        settings: s.clone(),
    };
    let out = worker::compute(&job, &mut cache);

    let folder = out_dir_for(&a.input, a.write.out.as_deref());
    if !a.write.dry_run {
        std::fs::create_dir_all(&folder).map_err(|e| {
            CliError::Usage(format!(
                "Could not create output folder {}: {e}",
                folder.display()
            ))
        })?;
    }
    let open_paths: Vec<PathBuf> = opened.sources.iter().map(|s| s.path.clone()).collect();
    let taken: Vec<&Path> = open_paths.iter().map(PathBuf::as_path).collect();
    let name = free_name(
        &folder,
        &files::out_name(&opened.sources[0].path, opened.sources.len() == 6),
        &taken,
    );
    let out_path = folder.join(name);

    let keys: &[&'static str] = if opened.sources.len() == 6 {
        &FACE_KEYS
    } else {
        &["source"]
    };
    let inputs: Vec<(&'static str, &Source)> = keys.iter().copied().zip(&opened.sources).collect();
    let bytes = cube_png(&out.cube, &inputs, &s);
    let plan = [Planned {
        path: out_path,
        bytes,
    }];
    let outcome = write_outputs(&plan, &open_paths, &a.write)?;

    let report = CubemapReport {
        command: "cubemap",
        inputs: open_paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
        source_type: source_type_str(source),
        face_size: out.cube.size,
        written: outcome.written,
        unchanged: outcome.unchanged,
        kept: outcome.kept,
        dry_run: outcome.dry_run,
    };

    if a.write.json {
        emit_json(&report)?;
    } else {
        print_outcome(&report.written, &report.unchanged, &report.kept);
    }
    Ok(if outcome.refused {
        EXIT_REFUSED
    } else {
        EXIT_OK
    })
}
