//! The five signals a layer mixes, made once per source and size.
use super::mask;
use crate::from_normal::input::Kind;
use crate::from_normal::maps::{self, CurvatureOpts};
use crate::from_normal::master::{self, Edges, Green, MasterOpts, MasterReport};
use crate::from_normal::sizes;
use crate::resample::resample;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use texcore::image::Rgba32F;

#[derive(Clone)]
pub struct Prepared {
    pub size: (u32, u32),
    pub wrap: bool,
    /// Brightness, fine detail, height, edges, crevices: normalised, row-major at `size`.
    pub signals: Arc<[Vec<f32>; 5]>,
    /// Lab of the albedo blurred at width/680, for colour masks.
    pub lab: Arc<Vec<[f32; 3]>>,
    pub has_normal: bool,
    /// What the master found in the normal: the green used, whether it was guessed, the seam hint. `None` without a
    /// normal.
    pub report: Option<MasterReport>,
}

/// Subtract the midpoint of the 5th and 95th percentiles, divide by half their range, clamp to ±2.
/// A range under 1e-6 gives all zeros.
pub fn normalise(v: &mut [f32]) {
    let Some(last) = v.len().checked_sub(1) else {
        return;
    };
    let mut sorted = v.to_vec();
    let mut pick = |pct: usize| {
        *sorted
            .select_nth_unstable_by(last * pct / 100, f32::total_cmp)
            .1
    };
    let (lo, hi) = (pick(5), pick(95));
    if hi - lo < 1e-6 {
        v.fill(0.0);
        return;
    }
    let (mid, half) = ((lo + hi) / 2.0, (hi - lo) / 2.0);
    v.iter_mut()
        .for_each(|x| *x = ((*x - mid) / half).clamp(-2.0, 2.0));
}

/// The raw height, edges and crevices of `normal`, at `size`, and the master's report.
fn shape(
    normal: &Rgba32F,
    size: (u32, u32),
    edges: Edges,
    green: Option<Green>,
    cancel: &AtomicBool,
) -> Result<([Vec<f32>; 3], MasterReport), String> {
    // The largest size the master offers that does not pass the output's; the smallest it offers when all do.
    let offered = sizes((normal.width, normal.height));
    let want = size.0.max(size.1).next_power_of_two();
    let long = offered
        .iter()
        .rev()
        .copied()
        .find(|&s| s <= want)
        .unwrap_or(offered[0]);
    let opts = MasterOpts {
        size: long,
        edges,
        green,
        ..Default::default()
    };
    let m = master::build(normal, &Kind::Normal, &opts, cancel).map_err(|e| e.to_string())?;
    let (w, h, wide) = (m.width as usize, m.height as usize, f64::from(m.width));
    let broad = maps::blur(&m.h, w, h, wide / 32.0, m.wrap);
    let near = maps::blur(&m.h, w, h, wide / 170.67, m.wrap);
    let line = CurvatureOpts {
        line_texels: (m.width as f32 / 1024.0).max(0.5),
        contrast: 1.0,
    };
    let edge = maps::curvature(&m, &line);
    let px = (0..m.h.len())
        .map(|i| {
            [
                (m.h[i] - broad[i]) as f32,
                edge.px[i] - 0.5,
                (near[i] - m.h[i]).max(0.0) as f32,
                0.0,
            ]
        })
        .collect();
    let packed = Rgba32F {
        width: m.width,
        height: m.height,
        px,
    };
    let at = resample(&packed, size);
    Ok((
        [0, 1, 2].map(|c| at.px.iter().map(|t| t[c]).collect()),
        m.report,
    ))
}

/// `Err` only when cancelled or when the master refuses the normal; the message is for the status line.
/// `green`: `None` lets the master guess, as on the Material tab.
pub fn prepare(
    albedo: &Rgba32F,
    normal: Option<&Rgba32F>,
    size: (u32, u32),
    edges: Edges,
    green: Option<Green>,
    cancel: &AtomicBool,
) -> Result<Prepared, String> {
    let stop = || match cancel.load(Ordering::Relaxed) {
        true => Err("cancelled".to_string()),
        false => Ok(()),
    };
    stop()?;
    if albedo.px.is_empty() || size.0 == 0 || size.1 == 0 {
        return Err("the image is empty".into());
    }
    let wrap = edges == Edges::Repeats;
    let (w, h) = (size.0 as usize, size.1 as usize);
    let at = resample(albedo, size);
    // A stored albedo channel is 0 to 1. A NaN or infinite one reads as 0, and a finite one outside the range is
    // clamped: an EXR's huge sentinel would overflow the sRGB curve into a NaN Lab.
    let stored = |v: f32| {
        if v.is_finite() {
            f64::from(v.clamp(0.0, 1.0))
        } else {
            0.0
        }
    };
    let rgb = [0, 1, 2].map(|c| at.px.iter().map(|t| stored(t[c])).collect::<Vec<f64>>());
    let luma: Vec<f64> = (0..w * h)
        .map(|i| 0.2126 * rgb[0][i] + 0.7152 * rgb[1][i] + 0.0722 * rgb[2][i])
        .collect();
    let soft = maps::blur(&luma, w, h, f64::from(size.0) / 256.0, wrap);
    stop()?;
    let [r, g, b] = rgb.map(|c| maps::blur(&c, w, h, f64::from(size.0) / 680.0, wrap));
    let lab: Vec<[f32; 3]> = (0..w * h)
        .into_par_iter()
        .map(|i| mask::lab([r[i] as f32, g[i] as f32, b[i] as f32]))
        .collect();
    let s0: Vec<f32> = luma.iter().map(|&v| v as f32).collect();
    let s1: Vec<f32> = luma
        .iter()
        .zip(&soft)
        .map(|(v, s)| (v - s) as f32)
        .collect();
    drop((at, r, g, b, luma, soft));
    stop()?;
    let ([height, edge, crevice], report) = match normal {
        Some(n) => {
            let (fields, report) = shape(n, size, edges, green, cancel)?;
            (fields, Some(report))
        }
        None => ([0, 1, 2].map(|_| vec![0.0; w * h]), None),
    };
    stop()?;
    let mut signals = [s0, s1, height, edge, crevice];
    signals.iter_mut().for_each(|s| normalise(s));
    Ok(Prepared {
        size,
        wrap,
        signals: Arc::new(signals),
        lab: Arc::new(lab),
        has_normal: normal.is_some(),
        report,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::from_normal::master::Edges;
    use crate::rough::testkit::{corr, flat, no, pair};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn normalise_centres_on_the_midpoint_then_clamps() {
        let mut v: Vec<f32> = (0..=100).map(|i| i as f32).collect(); // p05 = 5, p95 = 95
        normalise(&mut v);
        assert!((v[50]).abs() < 1e-5 && (v[95] - 1.0).abs() < 1e-5 && (v[5] + 1.0).abs() < 1e-5);
        let mut spike = vec![0.0f32; 1000];
        spike.extend([0.0, 1.0].repeat(100));
        spike.push(1e6);
        normalise(&mut spike);
        assert_eq!(spike.last(), Some(&2.0));
    }

    #[test]
    fn a_signal_with_no_range_is_zero() {
        let p = prepare(
            &flat(64, 64, [0.4, 0.3, 0.2]),
            None,
            (64, 64),
            Edges::Repeats,
            None,
            &no(),
        )
        .unwrap();
        assert!(p.signals.iter().all(|s| s.iter().all(|&v| v == 0.0)));
        assert!(!p.has_normal);
    }

    #[test]
    fn sizes_follow_the_albedo() {
        let (a, _) = pair(1000, 600);
        let (_, n) = pair(512, 512);
        let p = prepare(&a, Some(&n), (1000, 600), Edges::DoesNotRepeat, None, &no()).unwrap();
        assert_eq!(p.size, (1000, 600));
        assert!(p.signals.iter().all(|s| s.len() == 600_000) && p.lab.len() == 600_000);
        assert!(p.signals[2].iter().any(|&v| v != 0.0)); // the height came through
        assert!(p.has_normal && !p.wrap);
    }

    #[test]
    fn non_finite_texels_read_as_zero() {
        let (mut a, n) = pair(64, 64);
        a.px[10] = [f32::NAN, f32::INFINITY, 0.5, 1.0];
        let p = prepare(&a, Some(&n), (64, 64), Edges::Repeats, None, &no()).unwrap();
        assert!(p.signals.iter().flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn brightness_follows_the_albedo_and_crevices_sit_in_the_low_parts() {
        let (a, n) = pair(256, 256);
        let p = prepare(&a, Some(&n), (256, 256), Edges::Repeats, None, &no()).unwrap();
        assert!(
            corr(
                &p.signals[0],
                &a.px.iter().map(|t| t[0]).collect::<Vec<_>>()
            ) > 0.99
        );
        assert!(corr(&p.signals[2], &p.signals[4]) < -0.3); // crevices sit where the height is low
    }

    #[test]
    fn the_green_used_is_reported() {
        use crate::from_normal::master::Green;
        let (a, n) = pair(256, 256);
        let run = |normal, green| {
            prepare(&a, normal, (256, 256), Edges::Repeats, green, &no())
                .unwrap()
                .report
        };
        let told = run(Some(&n), Some(Green::Opengl)).expect("a report");
        assert_eq!((told.green, told.green_guessed), (Green::Opengl, false));
        let guessed = run(Some(&n), None).expect("a report");
        assert_eq!(
            (guessed.green, guessed.green_guessed),
            (Green::Directx, true)
        );
        assert!(run(None, None).is_none());
    }

    #[test]
    fn a_huge_texel_reads_as_white() {
        // An EXR sentinel: finite, but large enough to overflow the sRGB curve.
        let mut a = flat(64, 64, [0.4, 0.3, 0.2]);
        a.px[10] = [f32::MAX, f32::MAX, f32::MAX, 1.0];
        a.px[11] = [-f32::MAX, 0.3, 0.2, 1.0];
        let p = prepare(&a, None, (64, 64), Edges::Repeats, None, &no()).unwrap();
        assert!(p.signals.iter().flatten().all(|v| v.is_finite()));
        assert!(p.lab.iter().flatten().all(|v| v.is_finite()));
        let white = crate::rough::mask::lab([1.0, 1.0, 1.0]);
        assert!(
            p.lab[10]
                .iter()
                .zip(white)
                .all(|(x, y)| (x - y).abs() < 0.1),
            "{:?}",
            p.lab[10]
        );
    }

    #[test]
    fn a_bump_is_high_and_its_top_is_an_edge() {
        use crate::from_normal::master::tests::bump_normal;
        use crate::from_normal::master::Green;
        // One raised bump in the middle of a 256 tile, DirectX green.
        let p = prepare(
            &flat(256, 256, [0.5, 0.5, 0.5]),
            Some(&bump_normal(256)),
            (256, 256),
            Edges::Repeats,
            Some(Green::Directx),
            &no(),
        )
        .unwrap();
        let (top, corner) = (128 * 256 + 128, 0);
        // Height is the height without its broad shapes, so the flat ground far from the bump reads as neither high
        // nor low, and the lowest values sit on the bump's flank.
        let low = p.signals[2].iter().copied().fold(f32::INFINITY, f32::min);
        assert!(
            p.signals[2][top] > 0.5 && p.signals[2][corner].abs() < 0.1 && low < -0.5,
            "height {} {} {low}",
            p.signals[2][top],
            p.signals[2][corner]
        );
        assert!(p.signals[3][top] > 0.0, "edges {}", p.signals[3][top]);
        assert_eq!(
            p.signals[4][top],
            p.signals[4].iter().copied().fold(f32::INFINITY, f32::min),
            "the top is no crevice"
        );
    }

    #[test]
    fn a_cancelled_prepare_stops() {
        let (a, n) = pair(64, 64);
        let cancel = AtomicBool::new(true);
        assert!(prepare(&a, Some(&n), (64, 64), Edges::Repeats, None, &cancel).is_err());
    }
}
