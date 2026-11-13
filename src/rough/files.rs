//! The Roughness output's file name, its marker settings and its PNG.
use super::signals::Prepared;
use super::{Amounts, Mask, Settings};
use crate::from_normal::files::gray_png;
pub use crate::from_normal::files::Source;
use crate::from_normal::maps::Gray;
use crate::from_normal::master::Green;
use crate::marker::MapKind;
use serde_json::{json, Value};

pub fn out_name(base: &str) -> String {
    format!("{base}_roughness.png")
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
pub fn settings_json(s: &Settings, p: &Prepared, normal: Option<&Source>, planes: &[Option<&Source>]) -> Value {
    let layers: Vec<Value> = s
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let mask = match &l.mask {
                Mask::Whole => json!({ "kind": "whole" }),
                Mask::Colour { rgb, tolerance, softness } => json!({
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
    use crate::marker::{self, MapKind};
    use crate::from_normal::master::{Green, MasterReport};
    use crate::rough::signals::Prepared;
    use crate::rough::{Amounts, Layer, Mask, Settings, DARK_RECESSED};
    use std::path::PathBuf;

    /// What `settings_json` reads from a `Prepared`: the edges and the master's report.
    fn prepared(wrap: bool, report: Option<MasterReport>) -> Prepared {
        Prepared { size: (2, 2), wrap, signals: Default::default(), lab: Vec::new(), has_normal: report.is_some(), report }
    }

    fn opengl_guessed() -> Prepared {
        prepared(false, Some(MasterReport { green: Green::Opengl, green_guessed: true, ..Default::default() }))
    }

    fn src(name: &str, sha: &str) -> Source {
        Source { path: PathBuf::from(name), sha256: sha.into() }
    }

    fn recipe() -> Settings {
        Settings {
            layers: vec![
                Layer { mask: Mask::Colour { rgb: [0.8, 0.2, 0.2], tolerance: 10.0, softness: 5.0 }, base: 0.3, amounts: DARK_RECESSED },
                Layer { mask: Mask::Whole, base: 0.6, amounts: Amounts::default() },
            ],
            soften: 2.0,
            lowest: 0.04,
            highest: 1.0,
        }
    }

    fn png() -> Vec<u8> {
        let g = Gray { width: 2, height: 2, px: vec![0.1, 0.4, 0.6, 0.9] };
        let normal = src("rock_n.png", "bb");
        rough_png(&g, &src("rock.png", "aa"), settings_json(&recipe(), &opengl_guessed(), Some(&normal), &[None, None]))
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
        assert_eq!((&j["edges"], &j["green"], &j["green_guessed"]), (&json!("does-not-repeat"), &json!("opengl"), &json!(true)));
        assert_eq!(j["layers"][0]["mask"]["kind"], "colour");
        assert_eq!(j["layers"][0]["mask"]["tolerance"], 10.0);
        assert_eq!(j["layers"][0]["amounts"]["brightness"], -0.15);
        assert_eq!(j["layers"][1]["mask"]["kind"], "whole");
        assert_eq!(j["layers"][1]["base"], 0.6);
        assert_eq!((j["soften"].as_f64(), j["lowest"].as_f64()), (Some(2.0), Some(0.04)));
    }

    #[test]
    fn an_image_layer_records_its_file() {
        let s = Settings {
            layers: vec![
                Layer { mask: Mask::Image { invert: true, metal: true }, base: 0.3, amounts: Amounts::default() },
                Layer { mask: Mask::Whole, base: 0.6, amounts: Amounts::default() },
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
        let top = Layer { mask: Mask::Colour { rgb: pick, tolerance: 12.345_678, softness: 0.1 }, base: 0.123_456, amounts: DARK_RECESSED };
        let s = Settings { layers: vec![top, recipe().layers[1].clone()], soften: 1.234_567, lowest: 0.04, highest: 0.987_654_3 };
        let j = settings_json(&s, &prepared(true, None), None, &[None, None]);
        let back = |v: &Value| v.as_f64().unwrap() as f32;
        let mask = &j["layers"][0]["mask"];
        assert_eq!([0, 1, 2].map(|i| back(&mask["rgb"][i])), pick);
        assert_eq!((back(&mask["tolerance"]), back(&j["layers"][0]["base"])), (12.345_678, 0.123_456));
        assert_eq!((back(&j["soften"]), back(&j["highest"])), (1.234_567, 0.987_654_3));
        // And a short number stays short in the file.
        assert_eq!((j["layers"][1]["base"].to_string(), j["lowest"].to_string()), ("0.6".to_string(), "0.04".to_string()));
    }

    #[test]
    fn the_same_inputs_and_settings_give_the_same_file() {
        use crate::from_normal::master::Edges;
        use crate::rough::mix::mix;
        use crate::rough::signals::prepare;
        use crate::rough::testkit::{no, pair};
        // Everything from the inputs to the bytes, twice: a sum whose order changed between runs would show here.
        let file = || {
            let (a, n) = pair(256, 256);
            let p = prepare(&a, Some(&n), (256, 256), Edges::Repeats, None, &no()).unwrap();
            let top = Layer { mask: Mask::Colour { rgb: [0.6, 0.6, 0.6], tolerance: 10.0, softness: 20.0 }, base: 0.3, amounts: DARK_RECESSED };
            let amounts = Amounts { brightness: 0.5, fine_detail: 0.5, height: 0.5, edges: -0.5, crevices: 0.5 };
            let s = Settings { layers: vec![top, Layer { mask: Mask::Whole, base: 0.6, amounts }], soften: 1.0, lowest: 0.04, highest: 1.0 };
            let out = mix(&p, &[None, None], &s);
            assert!(out.masks[0].iter().any(|&v| v > 0.0 && v < 1.0), "the colour mask is not soft");
            rough_png(&out.rough, &src("rock.png", "aa"), settings_json(&s, &p, Some(&src("rock_n.png", "bb")), &[None, None]))
        };
        let first = file();
        assert!((0..4).all(|_| file() == first));
    }

    #[test]
    fn the_same_recipe_gives_the_same_bytes() {
        assert_eq!(png(), png());
    }
}
