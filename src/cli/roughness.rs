//! `texalith roughness <ALBEDO>` subcommand.
use super::args::{EdgesArg, GreenInArg, PresetArg, RoughnessArgs};
use super::{
    emit_json, finite_clamped, load_image_checked, load_json_arg, out_dir_for, print_outcome,
    write_outputs, CliError, KeptFile, EXIT_OK, EXIT_REFUSED,
};
use crate::export::{free_name, Planned};
use crate::from_normal::files::Source;
use crate::from_normal::master::{Edges, Green};
use crate::rnm::blend::red;
use crate::rough::files::{self, rough_png, settings_json};
use crate::rough::worker::{self, Cache, Job, JobLayer};
use crate::rough::{Amounts, Layer, Mask, DARK_RECESSED};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Deserialize)]
struct JsonAmounts {
    #[serde(default)]
    brightness: f32,
    #[serde(default)]
    fine_detail: f32,
    #[serde(default)]
    height: f32,
    #[serde(default)]
    edges: f32,
    #[serde(default)]
    crevices: f32,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum JsonMask {
    Whole,
    Colour {
        rgb: [f32; 3],
        #[serde(default = "default_tol")]
        tolerance: f32,
        #[serde(default = "default_tol")]
        softness: f32,
    },
    Image {
        file: PathBuf,
        #[serde(default)]
        invert: bool,
        #[serde(default)]
        metal: bool,
    },
}

fn default_tol() -> f32 {
    10.0
}

#[derive(Deserialize)]
struct JsonRoughLayer {
    mask: JsonMask,
    base: f32,
    #[serde(default)]
    amounts: Option<JsonAmounts>,
}

#[derive(Serialize)]
struct RoughnessReport {
    command: &'static str,
    albedo: String,
    normal: Option<String>,
    size: [u32; 2],
    mean: f32,
    p05: f32,
    p95: f32,
    flat_signals: Vec<&'static str>,
    written: Vec<String>,
    unchanged: Vec<String>,
    kept: Vec<KeptFile>,
    dry_run: bool,
}

const SIGNAL_NAMES: [&str; 5] = ["brightness", "fine_detail", "height", "edges", "crevices"];

pub fn run(a: RoughnessArgs) -> Result<i32, CliError> {
    let (alb_src, alb_img) = load_image_checked(&a.albedo, files::oversize, false)?;
    let mut open_paths: Vec<PathBuf> = vec![a.albedo.clone()];

    let normal_path = if let Some(n) = &a.normal {
        Some(n.clone())
    } else if !a.no_normal {
        files::sibling_normal(&a.albedo)
    } else {
        None
    };

    let (norm_src, norm_img) = match normal_path {
        Some(np) => {
            if let Some(why) = files::refuse_normal(&np) {
                return Err(CliError::Usage(why));
            }
            open_paths.push(np.clone());
            let (s, i) = load_image_checked(&np, files::oversize, false)?;
            (Some(s), Some(i))
        }
        None => (None, None),
    };

    let edges = match a.edges {
        EdgesArg::Repeats => Edges::Repeats,
        EdgesArg::NoRepeat => Edges::DoesNotRepeat,
    };
    let green = match a.green_in {
        GreenInArg::Guess => None,
        GreenInArg::Dx => Some(Green::Directx),
        GreenInArg::Gl => Some(Green::Opengl),
    };

    let mut job_layers: Vec<JobLayer> = Vec::new();
    let mut plane_sources: Vec<Option<Source>> = Vec::new();

    if let Some(json_arg) = &a.layers_json {
        let text = load_json_arg(json_arg)?;
        let specs: Vec<JsonRoughLayer> = serde_json::from_str(&text)
            .map_err(|e| CliError::Usage(format!("Invalid --layers-json: {e}")))?;
        if specs.is_empty() {
            return Err(CliError::Usage(
                "--layers-json must contain at least one layer".into(),
            ));
        }
        if !matches!(specs.last().map(|s| &s.mask), Some(JsonMask::Whole)) {
            return Err(CliError::Usage(
                "--layers-json bottom (last) layer must have mask kind 'whole'".into(),
            ));
        }
        for (i, sp) in specs.into_iter().enumerate() {
            let (mask, plane, p_src) = match sp.mask {
                JsonMask::Whole => (Mask::Whole, None, None),
                JsonMask::Colour {
                    rgb,
                    tolerance,
                    softness,
                } => (
                    Mask::Colour {
                        rgb: [
                            finite_clamped(rgb[0], 0.0, 1.0, "mask.rgb[0]")?,
                            finite_clamped(rgb[1], 0.0, 1.0, "mask.rgb[1]")?,
                            finite_clamped(rgb[2], 0.0, 1.0, "mask.rgb[2]")?,
                        ],
                        tolerance: finite_clamped(tolerance, 0.0, 50.0, "mask.tolerance")?,
                        softness: finite_clamped(softness, 0.0, 50.0, "mask.softness")?,
                    },
                    None,
                    None,
                ),
                JsonMask::Image {
                    file,
                    invert,
                    metal,
                } => {
                    open_paths.push(file.clone());
                    let (s, img) = load_image_checked(&file, files::oversize, false)?;
                    (
                        Mask::Image { invert, metal },
                        Some(Arc::new(red(&img))),
                        Some(s),
                    )
                }
            };
            let amounts = match sp.amounts {
                Some(am) => Amounts {
                    brightness: finite_clamped(am.brightness, -1.0, 1.0, "amounts.brightness")?,
                    fine_detail: finite_clamped(am.fine_detail, -1.0, 1.0, "amounts.fine_detail")?,
                    height: finite_clamped(am.height, -1.0, 1.0, "amounts.height")?,
                    edges: finite_clamped(am.edges, -1.0, 1.0, "amounts.edges")?,
                    crevices: finite_clamped(am.crevices, -1.0, 1.0, "amounts.crevices")?,
                },
                None => Amounts::default(),
            };
            job_layers.push(JobLayer {
                uid: i as u64 + 1,
                set: Layer {
                    mask,
                    base: finite_clamped(sp.base, 0.0, 1.0, "base")?,
                    amounts,
                },
                plane,
            });
            plane_sources.push(p_src);
        }
    } else {
        let mut amounts = match a.preset {
            Some(PresetArg::DarkRecessed) => DARK_RECESSED,
            None => Amounts::default(),
        };
        if let Some(v) = a.brightness {
            amounts.brightness = finite_clamped(v, -1.0, 1.0, "--brightness")?;
        }
        if let Some(v) = a.fine_detail {
            amounts.fine_detail = finite_clamped(v, -1.0, 1.0, "--fine-detail")?;
        }
        if let Some(v) = a.height {
            amounts.height = finite_clamped(v, -1.0, 1.0, "--height")?;
        }
        if let Some(v) = a.edges_amount {
            amounts.edges = finite_clamped(v, -1.0, 1.0, "--edges-amount")?;
        }
        if let Some(v) = a.crevices {
            amounts.crevices = finite_clamped(v, -1.0, 1.0, "--crevices")?;
        }
        job_layers.push(JobLayer {
            uid: 1,
            set: Layer {
                mask: Mask::Whole,
                base: finite_clamped(a.base.unwrap_or(0.6), 0.0, 1.0, "--base")?,
                amounts,
            },
            plane: None,
        });
        plane_sources.push(None);
    }

    let job = Job {
        id: 1,
        albedo: alb_img,
        normal: norm_img,
        edges,
        green,
        layers: job_layers,
        soften: finite_clamped(a.soften.unwrap_or(0.0), 0.0, 8.0, "--soften")?,
        lowest: finite_clamped(a.lowest.unwrap_or(0.0), 0.0, 1.0, "--lowest")?,
        highest: finite_clamped(a.highest.unwrap_or(1.0), 0.0, 1.0, "--highest")?,
        draft: false,
        cancel: Arc::new(AtomicBool::new(false)),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let mut cache = Cache::default();
    let out = worker::compute(&mut cache, &job)
        .map_err(CliError::Usage)?
        .ok_or_else(|| CliError::Internal("roughness job cancelled unexpectedly".into()))?;

    let folder = out_dir_for(&a.albedo, a.write.out.as_deref());
    if !a.write.dry_run {
        std::fs::create_dir_all(&folder).map_err(|e| {
            CliError::Usage(format!(
                "Could not create output folder {}: {e}",
                folder.display()
            ))
        })?;
    }
    let taken: Vec<&Path> = open_paths.iter().map(PathBuf::as_path).collect();
    let name = free_name(&folder, &files::out_name(&files::base(&a.albedo)), &taken);
    let out_path = folder.join(name);

    let plane_refs: Vec<Option<&Source>> = plane_sources.iter().map(Option::as_ref).collect();
    let recipe = settings_json(&out.settings, &out.prepared, norm_src.as_ref(), &plane_refs);
    let bytes = rough_png(&out.rough, &alb_src, recipe);
    let plan = [Planned {
        path: out_path,
        bytes,
    }];
    let outcome = write_outputs(&plan, &open_paths, &a.write)?;

    let flat_signals: Vec<&'static str> = SIGNAL_NAMES
        .iter()
        .zip(out.flat)
        .filter_map(|(&name, is_flat)| is_flat.then_some(name))
        .collect();

    let report = RoughnessReport {
        command: "roughness",
        albedo: a.albedo.to_string_lossy().into_owned(),
        normal: norm_src
            .as_ref()
            .map(|s| s.path.to_string_lossy().into_owned()),
        size: [out.rough.width, out.rough.height],
        mean: out.mean,
        p05: out.p05,
        p95: out.p95,
        flat_signals,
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
