//! `texalith material <INPUT>` subcommand.
use super::args::{EdgesArg, FlatArg, GreenInArg, GreenOutArg, MaterialArgs};
use super::{
    emit_json, finite_clamped, out_dir_for, print_outcome, write_outputs, CliError, KeptFile,
    EXIT_OK, EXIT_REFUSED,
};
use crate::from_normal::input::Kind;
use crate::from_normal::maps::FlatLevel;
use crate::from_normal::master::{Edges, Green};
use crate::from_normal::open;
use crate::from_normal::settings::Settings;
use crate::from_normal::worker::{self, Cache, Job};
use crate::marker::MapKind;
use crate::save;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::Arc;

#[derive(Serialize)]
struct MaterialReport {
    command: &'static str,
    input: String,
    kind: &'static str,
    size: [u32; 2],
    green_in: &'static str,
    green_guessed: bool,
    written: Vec<String>,
    unchanged: Vec<String>,
    kept: Vec<KeptFile>,
    dry_run: bool,
}

fn green_str(g: Green) -> &'static str {
    if g == Green::Opengl {
        "opengl"
    } else {
        "directx"
    }
}

fn apply_maps(s: &mut Settings, kind: &Kind, spec: &str) -> Result<(), CliError> {
    let mut t = crate::from_normal::settings::Ticks {
        height: false,
        parallax: false,
        normal: false,
        ao: false,
        curvature: false,
        cavity: false,
    };
    let mut any = false;
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        any = true;
        match part.to_ascii_lowercase().as_str() {
            "parallax" => t.parallax = true,
            "ao" => t.ao = true,
            "curvature" => t.curvature = true,
            "cavity" => t.cavity = true,
            "height" => t.height = true,
            "normal" => {
                if *kind == Kind::Normal {
                    return Err(CliError::Usage(
                        "'normal' output is only available for a height map input".into(),
                    ));
                }
                t.normal = true;
            }
            other => {
                return Err(CliError::Usage(format!(
                    "unknown map '{other}' (expected parallax, ao, curvature, cavity, height or normal)"
                )));
            }
        }
    }
    if !any {
        return Err(CliError::Usage("--maps must list at least one map".into()));
    }
    s.ticks = t;
    Ok(())
}

pub fn run(a: MaterialArgs) -> Result<i32, CliError> {
    let opened = open::open(&a.input).map_err(CliError::Usage)?;
    let src_dims = (opened.img.width, opened.img.height);
    let mut s = Settings::for_source(&opened.kind, src_dims);

    if let Some(maps) = &a.maps {
        apply_maps(&mut s, &opened.kind, maps)?;
    }
    if let Some(sz) = a.size {
        if !opened.sizes.contains(&sz) {
            return Err(CliError::Usage(format!(
                "--size {sz} is not valid for this source (choices: {:?})",
                opened.sizes
            )));
        }
        s.master.size = sz;
    }
    s.master.edges = match a.edges {
        EdgesArg::Repeats => Edges::Repeats,
        EdgesArg::NoRepeat => Edges::DoesNotRepeat,
    };
    if let Some(f) = a.flatten {
        s.master.flatten = finite_clamped(f, 0.0, 1.0, "--flatten")?;
    }
    if let Some(d) = a.depth {
        s.parallax.depth = finite_clamped(d, 0.01, 1.0, "--depth")?;
    }
    s.parallax.flat = match a.flat {
        FlatArg::MidGrey => FlatLevel::MidGrey,
        FlatArg::White => FlatLevel::White,
    };
    if let Some(sm) = a.smooth {
        s.parallax.smooth_texels = finite_clamped(sm, 0.0, 8.0, "--smooth")?;
    }
    s.parallax.invert = a.invert;
    if let Some(nd) = a.normal_depth {
        s.master.normal_depth_pct = finite_clamped(nd, 0.05, 5.0, "--normal-depth")?;
    }
    s.normal_green = match a.green_out {
        GreenOutArg::Dx => Green::Directx,
        GreenOutArg::Gl => Green::Opengl,
    };
    s.master.green = match a.green_in {
        GreenInArg::Guess => None,
        GreenInArg::Dx => Some(Green::Directx),
        GreenInArg::Gl => Some(Green::Opengl),
    };
    if let Some(v) = a.ao_reach {
        s.ao.reach = finite_clamped(v, 0.005, 0.25, "--ao-reach")?;
    }
    if let Some(v) = a.ao_strength {
        s.ao.darkness = finite_clamped(v, 0.0, 4.0, "--ao-strength")?;
    }
    if let Some(v) = a.surface_depth {
        s.ao.surface_depth = finite_clamped(v, 0.1, 10.0, "--surface-depth")?;
    }
    if let Some(v) = a.line_thickness {
        s.curvature.line_texels = finite_clamped(v, 0.25, 16.0, "--line-thickness")?;
    }
    if let Some(v) = a.contrast {
        s.curvature.contrast = finite_clamped(v, 0.1, 10.0, "--contrast")?;
    }
    if let Some(v) = a.crevice_width {
        s.crevice = Some(finite_clamped(v, 1.0, 64.0, "--crevice-width")?);
    }

    let mut cache = Cache::default();
    let job = Job {
        id: 1,
        img: opened.img.clone(),
        kind: Settings::job_kind(&opened.kind),
        settings: s.clone(),
        draft: false,
        compare: false,
        cancel: Arc::new(AtomicBool::new(false)),
        progress: Arc::new(AtomicU32::new(0)),
    };
    let mut out = worker::compute(&mut cache, &job)
        .map_err(CliError::Usage)?
        .ok_or_else(|| CliError::Internal("material job cancelled unexpectedly".into()))?;
    if a.match_normal {
        s.parallax.depth = out.match_depth.clamp(0.01, 1.0);
        let job2 = Job {
            id: 2,
            settings: s.clone(),
            ..job
        };
        out = worker::compute(&mut cache, &job2)
            .map_err(CliError::Usage)?
            .ok_or_else(|| CliError::Internal("material job cancelled unexpectedly".into()))?;
    }

    let folder = out_dir_for(&a.input, a.write.out.as_deref());
    if !a.write.dry_run {
        std::fs::create_dir_all(&folder).map_err(|e| {
            CliError::Usage(format!(
                "Could not create output folder {}: {e}",
                folder.display()
            ))
        })?;
    }
    let planned: Vec<(MapKind, crate::export::Planned)> = save::plan(&opened, &s, &out, &folder);
    let files: Vec<crate::export::Planned> = planned.into_iter().map(|(_, p)| p).collect();
    let sources = vec![a.input.clone()];
    let outcome = write_outputs(&files, &sources, &a.write)?;

    let report = MaterialReport {
        command: "material",
        input: a.input.to_string_lossy().into_owned(),
        kind: if matches!(opened.kind, Kind::Normal) {
            "normal"
        } else {
            "height"
        },
        size: [out.size.0, out.size.1],
        green_in: green_str(out.report.green),
        green_guessed: out.report.green_guessed,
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
