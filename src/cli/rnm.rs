//! `texalith rnm <BASE>` subcommand.
use super::args::RnmArgs;
use super::{
    emit_json, finite_in_range, load_image_checked, load_json_arg, out_dir_for, print_outcome,
    write_outputs, CliError, KeptFile, EXIT_OK, EXIT_REFUSED,
};
use crate::export::{free_name, Planned};
use crate::rnm::blend::{self, decode_base, red};
use crate::rnm::files::{self, rnm_png, Recorded};
use crate::rnm::{Input, Kind, Layer};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Deserialize)]
struct JsonLayer {
    kind: String,
    file: PathBuf,
    strength: Option<f32>,
    #[serde(default)]
    flip: bool,
    mask: Option<PathBuf>,
    ao: Option<PathBuf>,
    #[serde(default = "default_true")]
    use_ao: bool,
    ao_power: Option<f32>,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize)]
struct RnmReport {
    command: &'static str,
    base: String,
    size: [u32; 2],
    layers_used: usize,
    written: Vec<String>,
    unchanged: Vec<String>,
    kept: Vec<KeptFile>,
    dry_run: bool,
}

fn parse_kind(s: &str) -> Result<Kind, CliError> {
    match s.to_ascii_lowercase().as_str() {
        "bent" => Ok(Kind::Bent),
        "bump" => Ok(Kind::Bump),
        "detail" => Ok(Kind::Detail),
        other => Err(CliError::Usage(format!(
            "unknown layer kind '{other}' (expected bent, bump or detail)"
        ))),
    }
}

/// Parses `kind:path[:strength=F][:flip][:mask=PATH][:ao=PATH][:use-ao][:ao-power=F]`.
/// Preserves Windows drive-letter colons (e.g. `detail:C:\tex\d.png:strength=0.5`).
fn parse_layer_spec(spec: &str) -> Result<JsonLayer, CliError> {
    let (kind_str, rest) = spec.split_once(':').ok_or_else(|| {
        CliError::Usage(format!(
            "invalid --layer '{spec}': expected kind:path[:opts]"
        ))
    })?;
    let _ = parse_kind(kind_str)?;

    // Split on ':' except a single-letter Windows drive prefix (`C:\` or `C:/`).
    let mut parts: Vec<&str> = Vec::new();
    let bytes = rest.as_bytes();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b':' {
            let val_start = rest[start..i].find('=').map_or(start, |p| start + p + 1);
            let is_drive = i == val_start + 1
                && bytes[val_start].is_ascii_alphabetic()
                && bytes.get(i + 1).is_some_and(|&b| b == b'\\' || b == b'/');
            if !is_drive {
                parts.push(&rest[start..i]);
                start = i + 1;
            }
        }
        i += 1;
    }
    parts.push(&rest[start..]);

    let file = PathBuf::from(parts[0]);
    if file.as_os_str().is_empty() {
        return Err(CliError::Usage(format!(
            "invalid --layer '{spec}': missing file path"
        )));
    }
    let mut out = JsonLayer {
        kind: kind_str.to_string(),
        file,
        strength: None,
        flip: false,
        mask: None,
        ao: None,
        use_ao: true,
        ao_power: None,
    };
    for opt in &parts[1..] {
        if *opt == "flip" {
            out.flip = true;
        } else if *opt == "use-ao" {
            out.use_ao = true;
        } else if *opt == "no-ao" {
            out.use_ao = false;
        } else if let Some(v) = opt.strip_prefix("strength=") {
            out.strength = Some(
                v.parse()
                    .map_err(|_| CliError::Usage(format!("bad strength '{v}' in --layer")))?,
            );
        } else if let Some(v) = opt.strip_prefix("ao-power=") {
            out.ao_power = Some(
                v.parse()
                    .map_err(|_| CliError::Usage(format!("bad ao-power '{v}' in --layer")))?,
            );
        } else if let Some(v) = opt.strip_prefix("mask=") {
            out.mask = Some(PathBuf::from(v));
        } else if let Some(v) = opt.strip_prefix("ao=") {
            out.ao = Some(PathBuf::from(v));
        } else {
            return Err(CliError::Usage(format!(
                "unknown option '{opt}' in --layer '{spec}'"
            )));
        }
    }
    Ok(out)
}

pub fn run(a: RnmArgs) -> Result<i32, CliError> {
    let base_sz = texcore::load::image_size(&a.base).unwrap_or((0, 0));
    if let Some(why) = files::refuse(&a.base, base_sz) {
        return Err(CliError::Usage(why));
    }
    let (base_src, base_img) = load_image_checked(&a.base, files::oversize, true)?;
    if let Some(why) = files::refuse(&a.base, (base_img.width, base_img.height)) {
        return Err(CliError::Usage(why));
    }

    let mut specs: Vec<JsonLayer> = Vec::new();
    let mut open_paths: Vec<PathBuf> = vec![a.base.clone()];

    if !a.no_siblings && a.layers.is_empty() && a.layers_json.is_none() {
        let found = files::siblings(&a.base);
        for l in found.layers {
            specs.push(JsonLayer {
                kind: match l.kind {
                    Kind::Bent => "bent",
                    Kind::Bump => "bump",
                    Kind::Detail => "detail",
                }
                .into(),
                file: l.file,
                strength: Some(l.strength),
                flip: false,
                mask: l.mask,
                ao: if l.kind == Kind::Bent {
                    found.ao.clone()
                } else {
                    None
                },
                use_ao: found.ao.is_some(),
                ao_power: None,
            });
        }
    }
    for spec in &a.layers {
        specs.push(parse_layer_spec(spec)?);
    }
    if let Some(json_arg) = &a.layers_json {
        let text = load_json_arg(json_arg)?;
        let parsed: Vec<JsonLayer> = serde_json::from_str(&text)
            .map_err(|e| CliError::Usage(format!("Invalid --layers-json: {e}")))?;
        specs.extend(parsed);
    }

    let mut inputs: Vec<Input> = Vec::with_capacity(specs.len());
    let mut sources_meta: Vec<(
        Layer,
        crate::from_normal::files::Source,
        Option<crate::from_normal::files::Source>,
        Option<crate::from_normal::files::Source>,
    )> = Vec::with_capacity(specs.len());

    for spec in specs {
        let kind = parse_kind(&spec.kind)?;
        let mut set = Layer::new(kind);
        if let Some(st) = spec.strength {
            set.strength = finite_in_range(st, 0.0, 2.0, "strength")?;
        }
        set.flip = spec.flip;
        set.use_ao = spec.use_ao;
        if let Some(p) = spec.ao_power {
            set.ao_power = finite_in_range(p, 0.1, 8.0, "ao-power")?;
        }
        open_paths.push(spec.file.clone());
        let (f_src, f_img) = load_image_checked(&spec.file, files::oversize, true)?;
        let (mask_src, mask_img) = match &spec.mask {
            Some(mp) => {
                open_paths.push(mp.clone());
                let (s, i) = load_image_checked(mp, files::oversize, true)?;
                (Some(s), Some(Arc::new(red(&i))))
            }
            None => (None, None),
        };
        let (ao_src, ao_img) = match &spec.ao {
            Some(ap) => {
                open_paths.push(ap.clone());
                let (s, i) = load_image_checked(ap, files::oversize, true)?;
                (Some(s), Some(Arc::new(red(&i))))
            }
            None => (None, None),
        };
        inputs.push(Input {
            set,
            img: f_img,
            mask: mask_img,
            ao: ao_img,
        });
        sources_meta.push((set, f_src, mask_src, ao_src));
    }

    let mut work = decode_base(&base_img);
    drop(base_img);
    let (w, h) = (work.width, work.height);
    let layers_used = inputs.len();
    blend::apply(&mut work, &inputs);
    drop(inputs);
    let px = blend::encode(work);

    let folder = out_dir_for(&a.base, a.write.out.as_deref());
    if !a.write.dry_run {
        std::fs::create_dir_all(&folder).map_err(|e| {
            CliError::Usage(format!(
                "Could not create output folder {}: {e}",
                folder.display()
            ))
        })?;
    }
    let taken: Vec<&Path> = open_paths.iter().map(PathBuf::as_path).collect();
    let name = free_name(&folder, &files::out_name(&a.base), &taken);
    let out_path = folder.join(name);

    let recorded: Vec<Recorded> = sources_meta
        .iter()
        .map(|(set, file, mask, ao)| Recorded {
            set: *set,
            file,
            mask: mask.as_ref(),
            ao: ao.as_ref(),
        })
        .collect();
    let bytes = rnm_png(w, h, &px, &base_src, &recorded);
    let plan = [Planned {
        path: out_path,
        bytes,
    }];
    let outcome = write_outputs(&plan, &open_paths, &a.write)?;

    let report = RnmReport {
        command: "rnm",
        base: a.base.to_string_lossy().into_owned(),
        size: [w, h],
        layers_used,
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

#[cfg(test)]
mod tests {
    use super::parse_layer_spec;
    use std::path::PathBuf;

    #[test]
    fn parse_layer_spec_preserves_windows_drive_letters_in_mask_and_ao() {
        let s = parse_layer_spec(
            r"detail:C:\tex\d.png:mask=C:\tex\m.png:ao=D:/tex/a.png:strength=0.5:no-ao",
        )
        .expect("valid spec");
        assert_eq!(s.kind, "detail");
        assert_eq!(s.file, PathBuf::from(r"C:\tex\d.png"));
        assert_eq!(s.mask, Some(PathBuf::from(r"C:\tex\m.png")));
        assert_eq!(s.ao, Some(PathBuf::from("D:/tex/a.png")));
        assert_eq!(s.strength, Some(0.5));
        assert!(!s.use_ao);
    }
}
