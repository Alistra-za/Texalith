//! The Roughness output's file name, its marker settings and its PNG.
use super::signals::Prepared;
use super::{Amounts, Mask, Settings};
use crate::export::{ends_with_ascii_ci, file_name, strip_suffix_ascii_ci};
pub use crate::from_normal::files::Source;
use crate::from_normal::files::{file_stem, gray_png};
use crate::from_normal::maps::Gray;
use crate::from_normal::master::Green;
use crate::marker::{MapKind, MAX_SIDE};
use crate::tab::EXTENSIONS;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use texcore::image::Rgba32F;

pub fn out_name(base: &str) -> String {
    format!("{base}_roughness.png")
}

/// The albedo's stem without one trailing `_d`, `_diffuse`, `_albedo`, `_basecolor` or `_color` (ASCII, any case).
/// A stem that is nothing but the suffix is kept.
pub fn base(albedo: &Path) -> String {
    let mut stem = file_stem(albedo);
    if let Some(cut) = ["_diffuse", "_albedo", "_basecolor", "_color", "_d"]
        .iter()
        .find_map(|s| strip_suffix_ascii_ci(&stem, s))
    {
        let len = cut.len();
        stem.truncate(len);
    }
    stem
}

/// Why the Roughness tab will not read `path` at `size`, if it will not: a side above `marker::MAX_SIDE`.
pub fn oversize(path: &Path, size: (u32, u32)) -> Option<String> {
    (size.0 > MAX_SIDE || size.1 > MAX_SIDE).then(|| {
        format!("{} is {}x{}; the Roughness tab reads files up to {MAX_SIDE} on a side, so resize it first.", file_name(path), size.0, size.1)
    })
}

/// Why the Roughness tab will not read `path` as a normal, if it will not: a model-space `_msn` name.
pub fn refuse_normal(path: &Path) -> Option<String> {
    ends_with_ascii_ci(&file_stem(path), "_msn")
        .then(|| format!("{} is a model-space normal (_msn); the Roughness tab reads tangent-space normals only.", file_name(path)))
}

/// The file `<base>_n.<ext>` in the albedo's folder; between two extensions the earlier in `tab::EXTENSIONS` wins.
pub fn sibling_normal(albedo: &Path) -> Option<PathBuf> {
    let want = format!("{}_n", base(albedo).to_lowercase());
    let dir = albedo
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let entries = std::fs::read_dir(dir).ok()?;
    entries
        .flatten()
        .map(|e| e.path())
        .filter_map(|p| {
            let ext = p.extension()?.to_str()?;
            let rank = EXTENSIONS
                .iter()
                .position(|e| ext.eq_ignore_ascii_case(e))?;
            if p.file_name() == albedo.file_name()
                || file_stem(&p).to_lowercase() != want
                || !p.is_file()
            {
                return None;
            }
            // The name breaks a tie between two spellings of one extension, so the answer does not depend on the
            // folder's listing order.
            Some(((rank, file_name(&p)), p))
        })
        .min_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, p)| p)
}

/// The mean stored colour of a square of texels round `uv` (0 to 1 across and down), each channel clamped to 0..1
/// and a non-finite one read as 0. The square's side is `max(1, width / 340)`, about the width of the blur a colour
/// mask is measured on; it is cut at the image's edges.
pub fn pick_colour(albedo: &Rgba32F, uv: [f32; 2]) -> [f32; 3] {
    let (w, h) = (i64::from(albedo.width), i64::from(albedo.height));
    if w == 0 || h == 0 {
        return [0.0; 3];
    }
    let side = (w / 340).max(1);
    let span = |t: f32, n: i64| {
        let first = ((f64::from(t) * n as f64).floor() as i64).clamp(0, n - 1) - side / 2;
        first.max(0)..(first + side).min(n)
    };
    let (mut sum, mut count) = ([0.0f64; 3], 0.0f64);
    for y in span(uv[1], h) {
        for x in span(uv[0], w) {
            let t = albedo.px[(y * w + x) as usize];
            for c in 0..3 {
                sum[c] += if t[c].is_finite() {
                    f64::from(t[c].clamp(0.0, 1.0))
                } else {
                    0.0
                };
            }
            count += 1.0;
        }
    }
    sum.map(|s| (s / count) as f32)
}

/// An f32 setting as the marker stores it: the shortest decimal that reads back as the same f32, so 0.6 is
/// written 0.6 and a remake from the marker mixes with the very values this one did.
fn num(v: f32) -> f64 {
    v.to_string().parse().unwrap_or(0.0)
}

fn file(s: &Source) -> Value {
    json!({ "path": s.path.to_string_lossy(), "sha256": s.sha256 })
}

fn amounts(a: &Amounts) -> Value {
    json!({
        "brightness": num(a.brightness),
        "fine_detail": num(a.fine_detail),
        "height": num(a.height),
        "edges": num(a.edges),
        "crevices": num(a.crevices),
    })
}

/// The recipe a marker carries. `p` is what the map was mixed from: it gives the edges, and the green the master
/// used on the normal. `planes[i]` is the mask file of `layers[i]`, for `Mask::Image` layers.
pub fn settings_json(
    s: &Settings,
    p: &Prepared,
    normal: Option<&Source>,
    planes: &[Option<&Source>],
) -> Value {
    let layers: Vec<Value> = s
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let mask = match &l.mask {
                Mask::Whole => json!({ "kind": "whole" }),
                Mask::Colour {
                    rgb,
                    tolerance,
                    softness,
                } => json!({
                    "kind": "colour",
                    "rgb": rgb.map(num),
                    "tolerance": num(*tolerance),
                    "softness": num(*softness),
                }),
                Mask::Image { invert, metal } => json!({
                    "kind": "image",
                    "invert": invert,
                    "metal": metal,
                    "file": planes.get(i).copied().flatten().map(file),
                }),
            };
            json!({ "mask": mask, "base": num(l.base), "amounts": amounts(&l.amounts) })
        })
        .collect();
    let report = p.report.as_ref();
    json!({
        "normal": normal.map(file),
        "edges": if p.wrap { "repeats" } else { "does-not-repeat" },
        "green": report.map(|r| if r.green == Green::Opengl { "opengl" } else { "directx" }),
        "green_guessed": report.map(|r| r.green_guessed),
        "layers": layers,
        "soften": num(s.soften),
        "lowest": num(s.lowest),
        "highest": num(s.highest),
    })
}

/// A 16-bit grey PNG of the map with its marker; the marker's source is the albedo.
pub fn rough_png(g: &Gray, albedo: &Source, settings: Value) -> Vec<u8> {
    gray_png(g, MapKind::Roughness, albedo, settings, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::from_normal::master::{Green, MasterReport};
    use crate::marker::{self, MapKind};
    use crate::rough::signals::Prepared;
    use crate::rough::{Amounts, Layer, Mask, Settings, DARK_RECESSED};
    use std::path::{Path, PathBuf};
    use texcore::image::Rgba32F;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "texalith-rough-files-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_base_drops_one_colour_suffix() {
        let b = |n: &str| base(Path::new(n));
        assert_eq!(
            [
                b("C:/t/rock.png"),
                b("C:/t/Rock_d.dds"),
                b("C:/t/rock_Diffuse.png"),
                b("C:/t/rock_albedo.tga")
            ],
            ["rock", "Rock", "rock", "rock"]
        );
        assert_eq!(
            [
                b("C:/t/rock_basecolor.png"),
                b("C:/t/rock_color.png"),
                b("C:/t/_d.png"),
                b("C:/t/rock_n.png")
            ],
            ["rock", "rock", "_d", "rock_n"]
        );
        // One suffix only.
        assert_eq!(b("C:/t/rock_albedo_d.png"), "rock_albedo");
        assert_eq!(out_name(&b("C:/t/rock_d.png")), "rock_roughness.png");
    }

    #[test]
    fn a_side_over_8192_is_refused_and_8192_is_read() {
        let p = Path::new("C:/t/big.png");
        assert_eq!(oversize(p, (8192, 8192)), None);
        assert_eq!(oversize(p, (8193, 4)).unwrap(), "big.png is 8193x4; the Roughness tab reads files up to 8192 on a side, so resize it first.");
        assert!(oversize(p, (4, 8193)).is_some());
    }

    #[test]
    fn an_msn_name_is_refused_as_a_normal() {
        assert!(refuse_normal(Path::new("C:/t/body_MSN.dds"))
            .unwrap()
            .starts_with("body_MSN.dds is a model-space normal (_msn)"));
        assert_eq!(refuse_normal(Path::new("C:/t/body_n.dds")), None);
    }

    #[test]
    fn the_normal_beside_the_albedo_is_found() {
        // The .png wins over the .tga: it is earlier in EXTENSIONS. rock2_n.png is not rock's.
        let d = dir("sibling");
        for f in [
            "rock_d.png",
            "rock_n.tga",
            "rock_n.png",
            "rock2_n.png",
            "rock_n.txt",
        ] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        assert_eq!(
            sibling_normal(&d.join("rock_d.png")),
            Some(d.join("rock_n.png"))
        );
        let alone = dir("alone");
        for f in ["rock_d.png", "rock2_n.png"] {
            std::fs::write(alone.join(f), b"x").unwrap();
        }
        assert_eq!(sibling_normal(&alone.join("rock_d.png")), None);
        // An albedo that is itself named like the normal is not its own normal.
        let own = dir("own");
        std::fs::write(own.join("rock_n.png"), b"x").unwrap();
        assert_eq!(sibling_normal(&own.join("rock_n.png")), None);
    }

    #[test]
    fn a_pick_is_the_mean_of_its_square() {
        // 680 wide: the square is 2 texels wide. Columns 339 and 340 are red and blue, the rest green.
        let (red, green, blue) = (
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [0.0, 0.0, 1.0, 1.0],
        );
        let px = (0..680 * 4)
            .map(|i| match i % 680 {
                339 => red,
                340 => blue,
                _ => green,
            })
            .collect();
        let img = Rgba32F {
            width: 680,
            height: 4,
            px,
        };
        assert_eq!(pick_colour(&img, [340.0 / 680.0, 0.5]), [0.5, 0.0, 0.5]);
        // Cut at the image's edges.
        assert_eq!(pick_colour(&img, [0.0, 0.5]), [0.0, 1.0, 0.0]);
        assert_eq!(pick_colour(&img, [1.0, 0.5]), [0.0, 1.0, 0.0]);
        assert_eq!(pick_colour(&img, [f32::NAN, -3.0]), [0.0, 1.0, 0.0]);
        let odd = Rgba32F::new(4, 4, [f32::NAN, 2.0, -1.0, 1.0]);
        assert_eq!(pick_colour(&odd, [0.5, 0.5]), [0.0, 1.0, 0.0]);
        assert_eq!(
            pick_colour(
                &Rgba32F {
                    width: 0,
                    height: 0,
                    px: vec![]
                },
                [0.5, 0.5]
            ),
            [0.0; 3]
        );
    }

    /// What `settings_json` reads from a `Prepared`: the edges and the master's report.
    fn prepared(wrap: bool, report: Option<MasterReport>) -> Prepared {
        Prepared {
            size: (2, 2),
            wrap,
            signals: Default::default(),
            lab: Default::default(),
            has_normal: report.is_some(),
            report,
        }
    }

    fn opengl_guessed() -> Prepared {
        prepared(
            false,
            Some(MasterReport {
                green: Green::Opengl,
                green_guessed: true,
                ..Default::default()
            }),
        )
    }

    fn src(name: &str, sha: &str) -> Source {
        Source {
            path: PathBuf::from(name),
            sha256: sha.into(),
        }
    }

    fn recipe() -> Settings {
        Settings {
            layers: vec![
                Layer {
                    mask: Mask::Colour {
                        rgb: [0.8, 0.2, 0.2],
                        tolerance: 10.0,
                        softness: 5.0,
                    },
                    base: 0.3,
                    amounts: DARK_RECESSED,
                },
                Layer {
                    mask: Mask::Whole,
                    base: 0.6,
                    amounts: Amounts::default(),
                },
            ],
            soften: 2.0,
            lowest: 0.04,
            highest: 1.0,
        }
    }

    fn png() -> Vec<u8> {
        let g = Gray {
            width: 2,
            height: 2,
            px: vec![0.1, 0.4, 0.6, 0.9],
        };
        let normal = src("rock_n.png", "bb");
        rough_png(
            &g,
            &src("rock.png", "aa"),
            settings_json(&recipe(), &opengl_guessed(), Some(&normal), &[None, None]),
        )
    }

    #[test]
    fn the_file_is_named_for_the_albedo() {
        assert_eq!(out_name("rock"), "rock_roughness.png");
    }

    #[test]
    fn the_marker_holds_the_whole_recipe() {
        let m = marker::read(&png()).expect("a marker");
        assert_eq!(m.kind, MapKind::Roughness);
        assert_eq!(m.source_sha256, "aa");
        let j = &m.settings;
        assert_eq!(j["normal"]["sha256"], "bb");
        assert_eq!(
            (&j["edges"], &j["green"], &j["green_guessed"]),
            (&json!("does-not-repeat"), &json!("opengl"), &json!(true))
        );
        assert_eq!(j["layers"][0]["mask"]["kind"], "colour");
        assert_eq!(j["layers"][0]["mask"]["tolerance"], 10.0);
        assert_eq!(j["layers"][0]["amounts"]["brightness"], -0.15);
        assert_eq!(j["layers"][1]["mask"]["kind"], "whole");
        assert_eq!(j["layers"][1]["base"], 0.6);
        assert_eq!(
            (j["soften"].as_f64(), j["lowest"].as_f64()),
            (Some(2.0), Some(0.04))
        );
    }

    #[test]
    fn an_image_layer_records_its_file() {
        let s = Settings {
            layers: vec![
                Layer {
                    mask: Mask::Image {
                        invert: true,
                        metal: true,
                    },
                    base: 0.3,
                    amounts: Amounts::default(),
                },
                Layer {
                    mask: Mask::Whole,
                    base: 0.6,
                    amounts: Amounts::default(),
                },
            ],
            ..Settings::default()
        };
        let plane = src("metal.png", "cc");
        let j = settings_json(&s, &prepared(true, None), None, &[Some(&plane), None]);
        assert_eq!(j["edges"], "repeats");
        assert!(j["green"].is_null() && j["green_guessed"].is_null());
        assert_eq!(j["layers"][0]["mask"]["kind"], "image");
        assert_eq!(j["layers"][0]["mask"]["invert"], true);
        assert_eq!(j["layers"][0]["mask"]["metal"], true);
        assert_eq!(j["layers"][0]["mask"]["file"]["sha256"], "cc");
        assert!(j["normal"].is_null());
    }

    #[test]
    fn a_setting_reads_back_from_the_marker_as_the_same_f32() {
        let pick = [100.0 / 255.0, 7.0 / 255.0, 0.123_456_79];
        let top = Layer {
            mask: Mask::Colour {
                rgb: pick,
                tolerance: 12.345_678,
                softness: 0.1,
            },
            base: 0.123_456,
            amounts: DARK_RECESSED,
        };
        let s = Settings {
            layers: vec![top, recipe().layers[1].clone()],
            soften: 1.234_567,
            lowest: 0.04,
            highest: 0.987_654_3,
        };
        let j = settings_json(&s, &prepared(true, None), None, &[None, None]);
        let back = |v: &Value| v.as_f64().unwrap() as f32;
        let mask = &j["layers"][0]["mask"];
        assert_eq!([0, 1, 2].map(|i| back(&mask["rgb"][i])), pick);
        assert_eq!(
            (back(&mask["tolerance"]), back(&j["layers"][0]["base"])),
            (12.345_678, 0.123_456)
        );
        assert_eq!(
            (back(&j["soften"]), back(&j["highest"])),
            (1.234_567, 0.987_654_3)
        );
        // And a short number stays short in the file.
        assert_eq!(
            (j["layers"][1]["base"].to_string(), j["lowest"].to_string()),
            ("0.6".to_string(), "0.04".to_string())
        );
    }

    #[test]
    fn the_same_inputs_and_settings_give_the_same_file() {
        use crate::from_normal::master::Edges;
        use crate::rough::mix::{layer_mask, mix};
        use crate::rough::signals::prepare;
        use crate::rough::testkit::{no, pair};
        // Everything from the inputs to the bytes, twice: a sum whose order changed between runs would show here.
        let file = || {
            let (a, n) = pair(256, 256);
            let p = prepare(&a, Some(&n), (256, 256), Edges::Repeats, None, &no()).unwrap();
            let top = Layer {
                mask: Mask::Colour {
                    rgb: [0.6, 0.6, 0.6],
                    tolerance: 10.0,
                    softness: 20.0,
                },
                base: 0.3,
                amounts: DARK_RECESSED,
            };
            let amounts = Amounts {
                brightness: 0.5,
                fine_detail: 0.5,
                height: 0.5,
                edges: -0.5,
                crevices: 0.5,
            };
            let s = Settings {
                layers: vec![
                    top,
                    Layer {
                        mask: Mask::Whole,
                        base: 0.6,
                        amounts,
                    },
                ],
                soften: 1.0,
                lowest: 0.04,
                highest: 1.0,
            };
            let out = mix(&p, &[None, None], &s);
            assert!(
                layer_mask(&p, &s.layers[0].mask, None)
                    .unwrap()
                    .iter()
                    .any(|&v| v > 0.0 && v < 1.0),
                "the colour mask is not soft"
            );
            rough_png(
                &out.rough,
                &src("rock.png", "aa"),
                settings_json(&s, &p, Some(&src("rock_n.png", "bb")), &[None, None]),
            )
        };
        let first = file();
        assert!((0..4).all(|_| file() == first));
    }

    #[test]
    fn the_same_recipe_gives_the_same_bytes() {
        assert_eq!(png(), png());
    }
}
