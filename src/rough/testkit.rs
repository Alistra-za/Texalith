//! Test inputs for the roughness modules.
use engine::image::Rgba32F;
use std::f64::consts::TAU;
use std::sync::atomic::AtomicBool;

/// Albedo waves: cycles across the width, cycles down the height, amplitude.
const GREY: [(f64, f64, f64); 6] = [(3.0, 2.0, 0.2), (7.0, 5.0, 0.08), (13.0, 11.0, 0.06), (23.0, 19.0, 0.05), (43.0, 41.0, 0.04), (61.0, 59.0, 0.03)];
/// Height waves: cycles across, cycles down, amplitude in texels at a width of 1024.
const HEIGHT: [(f64, f64, f64); 6] = [(2.0, 3.0, 4.0), (5.0, 7.0, 1.6), (11.0, 13.0, 0.8), (19.0, 23.0, 0.5), (41.0, 43.0, 0.3), (59.0, 61.0, 0.2)];

/// A tiling pair with six octaves of waves each, so a blur of the wrong width keeps or drops the wrong ones.
/// Albedo grey = 0.5 + Σ a·sin(2π·cx·x/w)·cos(2π·cy·y/h) over `GREY`.
/// Normal from the height Σ a·sin(2π·cx·x/w)·sin(2π·cy·y/h) over `HEIGHT`, scaled with w. DirectX green.
/// Use sides of 256 or more where the pattern matters: 61 cycles alias below 128.
pub fn pair(w: u32, h: u32) -> (Rgba32F, Rgba32F) {
    let (fw, fh) = (f64::from(w), f64::from(h));
    let s = fw / 1024.0;
    let (mut albedo, mut normal) = (Vec::new(), Vec::new());
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (TAU * f64::from(x) / fw, TAU * f64::from(y) / fh);
            let g = (0.5 + GREY.iter().map(|&(cx, cy, a)| a * (cx * u).sin() * (cy * v).cos()).sum::<f64>()) as f32;
            albedo.push([g, g, g, 1.0]);
            let p = s * TAU / fw * HEIGHT.iter().map(|&(cx, cy, a)| a * cx * (cx * u).cos() * (cy * v).sin()).sum::<f64>();
            let q = s * TAU / fh * HEIGHT.iter().map(|&(cx, cy, a)| a * cy * (cx * u).sin() * (cy * v).cos()).sum::<f64>();
            let l = (p * p + q * q + 1.0).sqrt();
            normal.push([(-p / l * 0.5 + 0.5) as f32, (-q / l * 0.5 + 0.5) as f32, (1.0 / l * 0.5 + 0.5) as f32, 1.0]);
        }
    }
    (Rgba32F { width: w, height: h, px: albedo }, Rgba32F { width: w, height: h, px: normal })
}

pub fn flat(w: u32, h: u32, rgb: [f32; 3]) -> Rgba32F {
    Rgba32F::new(w, h, [rgb[0], rgb[1], rgb[2], 1.0])
}

/// Pearson's r.
pub fn corr(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    let n = a.len() as f64;
    let mean = |v: &[f32]| v.iter().map(|&x| f64::from(x)).sum::<f64>() / n;
    let (ma, mb) = (mean(a), mean(b));
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (&x, &y) in a.iter().zip(b) {
        let (dx, dy) = (f64::from(x) - ma, f64::from(y) - mb);
        sab += dx * dy;
        saa += dx * dx;
        sbb += dy * dy;
    }
    (sab / (saa * sbb).sqrt()) as f32
}

/// An `AtomicBool` that is not set.
pub fn no() -> AtomicBool {
    AtomicBool::new(false)
}
