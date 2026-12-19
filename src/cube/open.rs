//! Opening a cube source: one picture, or six face files found together from any one of them.
use super::import::{detect, face_tag, UNEQUAL};
use super::SourceType;
use crate::export::file_name;
use crate::from_normal::files::{source, Source};
use std::path::Path;
use std::sync::Arc;
use texcore::image::Rgba32F;
use texcore::transfer::game_gamma_to_linear;

/// The largest side a source keeps; a larger one is halved until it fits.
const MAX_SIDE: u32 = 8192;

/// One source and its image, or six in +X -X +Y -Y +Z -Z order. Images are linear light.
pub struct Opened {
    pub sources: Vec<Source>,
    pub imgs: Vec<Arc<Rgba32F>>,
    /// `Some(Faces)` for six face files, else what the picture's shape says.
    pub detected: Option<SourceType>,
}

/// `img` halved until no side is over 8192.
pub fn fit(mut img: Rgba32F) -> Rgba32F {
    while img.width > MAX_SIDE || img.height > MAX_SIDE {
        let size = ((img.width / 2).max(1), (img.height / 2).max(1));
        img = crate::resample::resample(&img, size).into_owned();
    }
    img
}

/// What an infinite texel (a clipped sun) becomes: far above any real light, and small enough that the blur and the
/// tone maths cannot overflow on it.
pub(crate) const SUN: f32 = 1e12;

/// A float file's light made usable: NaN and negative values become 0 and infinity becomes `SUN`.
fn finite(img: &mut Rgba32F) {
    for p in &mut img.px {
        for v in &mut p[..3] {
            // A NaN is not above 0, so it becomes 0 too.
            *v = if *v > 0.0 { v.min(SUN) } else { 0.0 };
        }
    }
}

/// `path` hashed and decoded to linear light: 8- and 16-bit codes through the game gamma, float files as they are
/// apart from `finite`.
fn load(path: &Path) -> Result<(Source, Arc<Rgba32F>), String> {
    let fail = |e: &dyn std::fmt::Display| format!("Could not read {}: {e}", file_name(path));
    let src = source(path).map_err(|e| fail(&e))?;
    let (mut img, info) = texcore::load::load_image(path).map_err(|e| fail(&e))?;
    if !info.is_float {
        for p in &mut img.px {
            for v in &mut p[..3] {
                *v = game_gamma_to_linear(*v);
            }
        }
    } else {
        // Before `fit`, whose resample would spread one bad texel over its neighbours.
        finite(&mut img);
    }
    Ok((src, Arc::new(fit(img))))
}

/// `path` opened. A name with a face tag (`_posx`, `_nz`, ...) opens all six face files beside it; with no other
/// face of its set there, it is one picture whose name happens to end that way (`times_square_ny.hdr`).
pub fn open(path: &Path) -> Result<Opened, String> {
    let single = || {
        let (src, img) = load(path)?;
        let detected = detect(&img);
        Ok(Opened {
            sources: vec![src],
            imgs: vec![img],
            detected,
        })
    };
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let Some((base, _)) = face_tag(&stem) else {
        return single();
    };
    if !path.exists() {
        return single();
    }
    let bare = path.parent().is_none_or(|p| p.as_os_str().is_empty());
    let dir = if bare {
        Path::new(".")
    } else {
        path.parent().unwrap()
    };
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let long = stem.len() - base.len() == 5;
    let siblings: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("Could not read {}: {e}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(&ext))
        })
        .map(|p| {
            if bare {
                p.strip_prefix(".").unwrap_or(&p).to_path_buf()
            } else {
                p
            }
        })
        .collect();
    let found: Vec<_> = (0..6)
        .map(|k| {
            siblings.iter().find(|p| {
                let s = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                face_tag(&s).is_some_and(|(b, i)| i == k && b.eq_ignore_ascii_case(base))
            })
        })
        .collect();
    let tags = if long {
        ["posx", "negx", "posy", "negy", "posz", "negz"]
    } else {
        ["px", "nx", "py", "ny", "pz", "nz"]
    };
    let missing: Vec<String> = (0..6)
        .filter(|&k| found[k].is_none())
        .map(|k| format!("{base}_{}.{ext}", tags[k]))
        .collect();
    if missing.len() == 5 {
        return single();
    }
    if !missing.is_empty() {
        return Err(format!(
            "{} is one of six face files, but {} is missing.",
            file_name(path),
            missing.join(", ")
        ));
    }
    let mut sources = Vec::new();
    let mut imgs = Vec::new();
    for p in found.into_iter().flatten() {
        let (src, img) = load(p)?;
        sources.push(src);
        imgs.push(img);
    }
    let e = imgs[0].width;
    if imgs.iter().any(|i| i.width != e || i.height != e) {
        return Err(UNEQUAL.into());
    }
    Ok(Opened {
        sources,
        imgs,
        detected: Some(SourceType::Faces),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cube::SourceType;
    use std::path::PathBuf;

    fn folder(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("texalith-cube-open-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// An 8-bit RGB PNG of `w` x `h` filled with `code`.
    fn png8(path: &Path, w: u32, h: u32, code: u8) {
        let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
        let mut e = png::Encoder::new(file, w, h);
        e.set_color(png::ColorType::Rgb);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()
            .unwrap()
            .write_image_data(&vec![code; (w * h * 3) as usize])
            .unwrap();
    }

    const TAGS: [&str; 6] = ["posx", "negx", "posy", "negy", "posz", "negz"];

    #[test]
    fn infinite_nan_and_negative_light_is_made_usable() {
        let mut img = Rgba32F::new(2, 1, [0.25, 0.5, 2.0, 1.0]);
        img.px[0] = [f32::INFINITY, f32::NAN, -3.0, 1.0];
        finite(&mut img);
        assert_eq!(img.px[0], [SUN, 0.0, 0.0, 1.0]);
        assert_eq!(img.px[1], [0.25, 0.5, 2.0, 1.0]);
    }

    #[test]
    fn a_float_file_with_a_clipped_sun_opens_with_usable_light() {
        let d = folder("exr-sun");
        let p = d.join("sky.exr");
        let mut img = image::Rgb32FImage::from_pixel(8, 4, image::Rgb([0.25, 0.5, 2.0]));
        img.put_pixel(3, 1, image::Rgb([f32::INFINITY, f32::NAN, -3.0]));
        img.save(&p).unwrap();
        let o = open(&p).unwrap();
        let px = &o.imgs[0].px;
        assert!(
            px.iter()
                .all(|t| t[..3].iter().all(|v| v.is_finite() && *v >= 0.0)),
            "{:?}",
            px[8 + 3]
        );
        assert_eq!(px[8 + 3][..3], [SUN, 0.0, 0.0]);
        assert_eq!(px[0][..3], [0.25, 0.5, 2.0]);
    }

    #[test]
    fn an_8_bit_source_is_decoded_with_game_gamma() {
        let d = folder("gamma");
        let p = d.join("sky.png");
        png8(&p, 8, 4, 128);
        let o = open(&p).unwrap();
        let want = (128.0f32 / 255.0).powf(1.6);
        let px = o.imgs[0].at(3, 2);
        for k in 0..3 {
            assert!((px[k] - want).abs() < 1e-6, "{px:?} vs {want}");
        }
        assert_eq!(px[3], 1.0);
        assert_eq!(o.detected, Some(SourceType::Panorama));
        assert_eq!(o.sources.len(), 1);
        assert_eq!(o.sources[0].path, p);
    }

    #[test]
    fn a_source_over_8192_is_halved() {
        let big = fit(Rgba32F::new(8200, 10, [0.5; 4]));
        assert_eq!((big.width, big.height), (4100, 5));
        let edge = fit(Rgba32F::new(8192, 10, [0.5; 4]));
        assert_eq!((edge.width, edge.height), (8192, 10));
    }

    #[test]
    fn six_face_files_open_together() {
        let d = folder("six");
        for (k, t) in TAGS.iter().enumerate() {
            png8(&d.join(format!("room_{t}.png")), 4, 4, 40 * k as u8);
        }
        let o = open(&d.join("room_negy.png")).unwrap();
        assert_eq!(o.detected, Some(SourceType::Faces));
        let names: Vec<String> = o
            .sources
            .iter()
            .map(|s| s.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, TAGS.map(|t| format!("room_{t}.png")));
        assert_eq!(o.imgs.len(), 6);
        assert!(
            o.imgs[5].at(0, 0)[0] > o.imgs[4].at(0, 0)[0],
            "the images follow the sources' order"
        );
    }

    #[test]
    fn a_missing_face_file_is_named() {
        let d = folder("missing");
        for t in TAGS.iter().filter(|t| **t != "posz") {
            png8(&d.join(format!("room_{t}.png")), 4, 4, 100);
        }
        let e = open(&d.join("room_negy.png")).err().unwrap();
        assert_eq!(
            e,
            "room_negy.png is one of six face files, but room_posz.png is missing."
        );
    }

    #[test]
    fn a_lone_picture_whose_name_ends_like_a_face_opens_as_one_picture() {
        let d = folder("lone");
        let p = d.join("times_square_ny.png");
        png8(&p, 8, 4, 100);
        // Another picture beside it that is no face of the same set.
        png8(&d.join("harbour.png"), 8, 4, 100);
        let o = open(&p).unwrap();
        assert_eq!(o.sources.len(), 1);
        assert_eq!(o.detected, Some(SourceType::Panorama));
    }
}
