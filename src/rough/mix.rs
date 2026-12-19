//! The layers mixed into one roughness map.
use super::signals::Prepared;
use super::{mask, Mask, Settings, SCALE};
use crate::from_normal::maps::{blur, Gray};
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct Output {
    pub rough: Gray,
    pub mean: f32,
    pub p05: f32,
    pub p95: f32,
}

/// The mask of one layer at `p.size`. `None` for `Mask::Whole`. An `Image` mask with no plane is all zeros.
pub fn layer_mask(p: &Prepared, mask: &Mask, plane: Option<&Gray>) -> Option<Vec<f32>> {
    match mask {
        Mask::Whole => None,
        Mask::Colour {
            rgb,
            tolerance,
            softness,
        } => Some(mask::colour(p, *rgb, *tolerance, *softness)),
        Mask::Image { invert, .. } => Some(match plane {
            Some(plane) => mask::image(plane, p.size, *invert),
            None => vec![0.0; p.size.0 as usize * p.size.1 as usize],
        }),
    }
}

/// `masks[i]` is `layer_mask` of `s.layers[i]`. `None` when `cancel` is set; it is read before each layer and
/// before Soften.
pub fn mix_masks(
    p: &Prepared,
    masks: &[Option<&[f32]>],
    s: &Settings,
    cancel: &AtomicBool,
) -> Option<Output> {
    let (w, h) = (p.size.0 as usize, p.size.1 as usize);
    let n = w * h;
    let mut out = vec![0.0f32; n];
    for (i, layer) in s.layers.iter().enumerate().rev() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        // No mask is the whole texture: every weight is 1.
        let m = masks.get(i).copied().flatten();
        // Summed in texel order, not with rayon: a parallel sum changes with the thread split, and the same recipe
        // must give the same bytes.
        let weight: f64 = m.map_or(n as f64, |m| m.iter().map(|&v| f64::from(v)).sum());
        // value = base + Σ pull × (signal − its mean under the mask), with the means folded into `offset`.
        let pull = layer.amounts.array().map(|a| a * SCALE);
        let mut offset = layer.base;
        for (k, signal) in p.signals.iter().enumerate() {
            let sum: f64 = match m {
                _ if weight < 1e-6 => 0.0,
                Some(m) => m
                    .iter()
                    .zip(signal)
                    .map(|(&a, &b)| f64::from(a) * f64::from(b))
                    .sum(),
                None => signal.iter().map(|&b| f64::from(b)).sum(),
            };
            let mean = if weight < 1e-6 { 0.0 } else { sum / weight };
            offset -= pull[k] * mean as f32;
        }
        let value = |j: usize| offset + (0..5).map(|k| pull[k] * p.signals[k][j]).sum::<f32>();
        match m {
            Some(m) => out
                .par_iter_mut()
                .enumerate()
                .for_each(|(j, o)| *o = *o * (1.0 - m[j]) + value(j) * m[j]),
            None => out
                .par_iter_mut()
                .enumerate()
                .for_each(|(j, o)| *o = value(j)),
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    if s.soften > 0.0 {
        let wide: Vec<f64> = out.iter().map(|&v| f64::from(v)).collect();
        let sigma = f64::from(s.soften) * w as f64 / 1024.0;
        out = blur(&wide, w, h, sigma, p.wrap)
            .into_iter()
            .map(|v| v as f32)
            .collect();
    }
    let unit = |v: f32, or: f32| if v.is_nan() { or } else { v.clamp(0.0, 1.0) };
    let (a, b) = (unit(s.lowest, 0.0), unit(s.highest, 1.0));
    let (lo, hi) = (a.min(b), a.max(b));
    out.iter_mut().for_each(|v| *v = v.clamp(lo, hi));
    let mean = (out.iter().map(|&v| f64::from(v)).sum::<f64>() / n.max(1) as f64) as f32;
    let mut sorted = out.clone();
    let mut pick = |pct: usize| match n {
        0 => 0.0,
        _ => {
            *sorted
                .select_nth_unstable_by((n - 1) * pct / 100, f32::total_cmp)
                .1
        }
    };
    let (p05, p95) = (pick(5), pick(95));
    Some(Output {
        rough: Gray {
            width: p.size.0,
            height: p.size.1,
            px: out,
        },
        mean,
        p05,
        p95,
    })
}

/// `planes[i]` is the mask image of `layers[i]`; an `Image` layer with no plane has an empty mask.
pub fn mix(p: &Prepared, planes: &[Option<&Gray>], s: &Settings) -> Output {
    let made: Vec<Option<Vec<f32>>> = s
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| layer_mask(p, &l.mask, planes.get(i).copied().flatten()))
        .collect();
    let refs: Vec<Option<&[f32]>> = made.iter().map(|m| m.as_deref()).collect();
    mix_masks(p, &refs, s, &AtomicBool::new(false)).expect("the flag is never set")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::from_normal::master::{Edges, Green};
    use crate::resample::resample;
    use crate::rough::signals::prepare;
    use crate::rough::testkit::{no, pair};
    use crate::rough::{Amounts, Layer, Mask, Settings};
    use texcore::image::Rgba32F;

    fn prep(a: &Rgba32F, n: &Rgba32F) -> Prepared {
        prepare(
            a,
            Some(n),
            (a.width, a.height),
            Edges::Repeats,
            Some(Green::Directx),
            &no(),
        )
        .unwrap()
    }

    fn prep_pair(side: u32) -> Prepared {
        let (a, n) = pair(side, side);
        prep(&a, &n)
    }

    fn whole(base: f32, amounts: Amounts) -> Layer {
        Layer {
            mask: Mask::Whole,
            base,
            amounts,
        }
    }

    fn one(layer: Layer) -> Settings {
        Settings {
            layers: vec![layer],
            ..Settings::default()
        }
    }

    fn all(v: f32) -> Amounts {
        Amounts {
            brightness: v,
            fine_detail: v,
            height: v,
            edges: v,
            crevices: v,
        }
    }

    fn bright(v: f32) -> Amounts {
        Amounts {
            brightness: v,
            ..Amounts::default()
        }
    }

    /// The settings of checks 3 and 4.
    fn busy() -> Settings {
        let amounts = Amounts {
            brightness: 0.5,
            fine_detail: 0.5,
            height: 0.5,
            edges: -0.5,
            crevices: 0.5,
        };
        Settings {
            soften: 1.0,
            ..one(whole(0.5, amounts))
        }
    }

    fn mean(v: &[f32]) -> f32 {
        (v.iter().map(|&x| f64::from(x)).sum::<f64>() / v.len() as f64) as f32
    }

    fn variance(v: &[f32]) -> f32 {
        let m = mean(v);
        mean(&v.iter().map(|x| (x - m).powi(2)).collect::<Vec<_>>())
    }

    fn roll(img: &Rgba32F, dx: u32, dy: u32) -> Rgba32F {
        let (w, h) = (img.width, img.height);
        let px = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| img.at((x + w - dx) % w, (y + h - dy) % h))
            .collect();
        Rgba32F {
            width: w,
            height: h,
            px,
        }
    }

    /// The left half 1, the right half 0.
    fn left_half(side: u32) -> Gray {
        let px = (0..side * side)
            .map(|i| if i % side < side / 2 { 1.0 } else { 0.0 })
            .collect();
        Gray {
            width: side,
            height: side,
            px,
        }
    }

    fn three_layers() -> (Prepared, Gray, Settings) {
        let (a, n, plane, s) = crate::rough::testkit::three_layers();
        (prep(&a, &n), plane, s)
    }

    #[test]
    fn a_three_layer_recipe_keeps_its_bytes() {
        use sha2::{Digest, Sha256};
        let (p, plane, s) = three_layers();
        let o = mix(&p, &[None, Some(&plane), None], &s);
        let bytes: Vec<u8> = o.rough.px.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert!(
            layer_mask(&p, &s.layers[0].mask, None)
                .unwrap()
                .iter()
                .any(|&v| v > 0.0 && v < 1.0),
            "the colour mask is not soft"
        );
        assert_eq!(
            format!("{:x}", Sha256::digest(&bytes)),
            "c5862d7086aabd7d5212c6280dd2077677b35ae3a08570464790effc337e6032"
        );
        assert_eq!(
            [o.mean, o.p05, o.p95].map(f32::to_bits),
            [1050528864, 1040299583, 1057086587]
        );
    }

    #[test]
    fn a_whole_layer_has_no_mask_plane() {
        assert_eq!(layer_mask(&prep_pair(64), &Mask::Whole, None), None);
    }

    #[test]
    fn an_image_mask_is_its_plane_and_zeros_without_one() {
        let p = prep_pair(64);
        let plane = Gray {
            width: 64,
            height: 64,
            px: (0..64 * 64).map(|i| (i % 64) as f32 / 63.0).collect(),
        };
        let m = Mask::Image {
            invert: false,
            metal: false,
        };
        assert_eq!(layer_mask(&p, &m, Some(&plane)), Some(plane.px.clone()));
        assert_eq!(layer_mask(&p, &m, None), Some(vec![0.0; 64 * 64]));
    }

    #[test]
    fn mix_masks_gives_what_mix_gives() {
        let (p, plane, s) = three_layers();
        let planes = [None, Some(&plane), None];
        let made: Vec<Option<Vec<f32>>> = s
            .layers
            .iter()
            .zip(planes)
            .map(|(l, pl)| layer_mask(&p, &l.mask, pl))
            .collect();
        let refs: Vec<Option<&[f32]>> = made.iter().map(|m| m.as_deref()).collect();
        let a = mix_masks(&p, &refs, &s, &no()).expect("not cancelled");
        assert_eq!(a.rough.px, mix(&p, &planes, &s).rough.px);
    }

    #[test]
    fn a_cancelled_mix_gives_nothing() {
        let (p, _, s) = three_layers();
        let set = std::sync::atomic::AtomicBool::new(true);
        assert!(mix_masks(&p, &[None, None, None], &s, &set).is_none());
    }

    #[test]
    fn a_layer_with_no_amounts_is_flat_at_base() {
        let p = prep_pair(64);
        let o = mix(&p, &[None], &Settings::default());
        assert_eq!(
            (o.rough.width, o.rough.height, o.rough.px.len()),
            (64, 64, 64 * 64)
        );
        assert!(o.rough.px.iter().all(|&v| v == 0.6));
        assert!((o.mean - 0.6).abs() < 1e-6 && o.p05 == 0.6 && o.p95 == 0.6);
        assert_eq!(layer_mask(&p, &Mask::Whole, None), None);
    }

    #[test]
    fn base_is_the_mean_under_the_mask() {
        let o = mix(&prep_pair(256), &[None], &one(whole(0.5, all(0.2))));
        let (lo, hi) = o
            .rough
            .px
            .iter()
            .fold((1.0f32, 0.0f32), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(lo > 0.0 && hi < 1.0, "the clamp was reached: {lo} to {hi}");
        assert!(hi - lo > 0.1, "the amounts did nothing");
        assert!((o.mean - 0.5).abs() < 1e-3, "{}", o.mean);
        assert!(o.p05 < o.mean && o.mean < o.p95);
    }

    #[test]
    fn an_amount_of_one_moves_the_bright_end_by_a_quarter() {
        let p = prep_pair(256);
        let o = mix(&p, &[None], &one(whole(0.5, bright(1.0))));
        let s = &p.signals[0];
        let i = (0..s.len())
            .min_by(|&a, &b| (s[a] - 1.0).abs().total_cmp(&(s[b] - 1.0).abs()))
            .unwrap();
        assert!((s[i] - 1.0).abs() < 0.01);
        assert!((o.rough.px[i] - (0.5 + 0.25 * (s[i] - mean(s)))).abs() < 1e-3);
    }

    #[test]
    fn a_negative_amount_inverts_the_pattern() {
        let p = prep_pair(256);
        let (a, b) = (
            mix(&p, &[None], &one(whole(0.5, bright(-1.0)))),
            mix(&p, &[None], &one(whole(0.5, bright(1.0)))),
        );
        assert!(a
            .rough
            .px
            .iter()
            .zip(&b.rough.px)
            .all(|(a, b)| ((a - 0.5) + (b - 0.5)).abs() < 1e-5));
        assert!(variance(&a.rough.px) > 1e-3);
    }

    #[test]
    fn the_top_layer_covers_by_its_mask() {
        let top = Layer {
            mask: Mask::Image {
                invert: false,
                metal: false,
            },
            base: 0.9,
            amounts: Amounts::default(),
        };
        let s = Settings {
            layers: vec![top, whole(0.2, Amounts::default())],
            ..Settings::default()
        };
        let plane = left_half(64);
        let p = prep_pair(64);
        let o = mix(&p, &[Some(&plane), None], &s);
        assert!((0..64 * 64).all(|i| o.rough.px[i] == if i % 64 < 32 { 0.9 } else { 0.2 }));
        assert_eq!(
            layer_mask(&p, &s.layers[0].mask, Some(&plane)),
            Some(plane.px.clone())
        );
        assert_eq!(layer_mask(&p, &s.layers[1].mask, None), None);
    }

    #[test]
    fn a_layer_centres_its_signals_under_its_own_mask() {
        // The top layer covers the bright texels only, so the mean brightness under its mask is far from the whole
        // texture's. Its mean roughness there is still its Base.
        let p = prep_pair(256);
        let plane = Gray {
            width: 256,
            height: 256,
            px: p.signals[0]
                .iter()
                .map(|&v| if v > 0.0 { 1.0 } else { 0.0 })
                .collect(),
        };
        let under: Vec<f32> = p.signals[0].iter().copied().filter(|&v| v > 0.0).collect();
        assert!(
            mean(&under) - mean(&p.signals[0]) > 0.3,
            "the mask does not move the mean"
        );
        let top = Layer {
            mask: Mask::Image {
                invert: false,
                metal: false,
            },
            base: 0.7,
            amounts: bright(0.5),
        };
        let s = Settings {
            layers: vec![top, whole(0.2, Amounts::default())],
            ..Settings::default()
        };
        let o = mix(&p, &[Some(&plane), None], &s);
        let covered: Vec<f32> = (0..256 * 256)
            .filter(|&i| plane.px[i] == 1.0)
            .map(|i| o.rough.px[i])
            .collect();
        assert!((mean(&covered) - 0.7).abs() < 1e-3, "{}", mean(&covered));
        assert!(variance(&covered) > 1e-4);
    }

    #[test]
    fn an_empty_mask_changes_nothing() {
        let p = prep_pair(64);
        let top = Layer {
            mask: Mask::Colour {
                rgb: [0.0, 1.0, 0.0],
                tolerance: 5.0,
                softness: 0.0,
            },
            base: 0.9,
            amounts: all(1.0),
        };
        let bottom = whole(0.4, bright(0.5));
        let both = mix(
            &p,
            &[None, None],
            &Settings {
                layers: vec![top.clone(), bottom.clone()],
                ..Settings::default()
            },
        );
        assert!(both.rough.px.iter().all(|v| v.is_finite()));
        assert_eq!(both.rough, mix(&p, &[None], &one(bottom)).rough);
        assert!(layer_mask(&p, &top.mask, None)
            .unwrap()
            .iter()
            .all(|&v| v == 0.0));
    }

    #[test]
    fn an_image_layer_without_a_file_changes_nothing() {
        let p = prep_pair(64);
        let top = Layer {
            mask: Mask::Image {
                invert: true,
                metal: false,
            },
            base: 0.9,
            amounts: all(1.0),
        };
        let bottom = whole(0.4, bright(0.5));
        let s = Settings {
            layers: vec![top, bottom.clone()],
            ..Settings::default()
        };
        for planes in [&[None, None][..], &[][..]] {
            let both = mix(&p, planes, &s);
            assert_eq!(both.rough, mix(&p, &[None], &one(bottom.clone())).rough);
            assert_eq!(
                layer_mask(&p, &s.layers[0].mask, None),
                Some(vec![0.0; 64 * 64])
            );
        }
    }

    #[test]
    fn lowest_above_highest_is_swapped() {
        let s = Settings {
            lowest: 0.7,
            highest: 0.3,
            ..one(whole(0.9, Amounts::default()))
        };
        assert!(mix(&prep_pair(64), &[None], &s)
            .rough
            .px
            .iter()
            .all(|&v| v == 0.7));
    }

    #[test]
    fn limits_that_are_not_numbers_read_as_0_and_1() {
        let s = Settings {
            lowest: f32::NAN,
            highest: f32::NAN,
            ..one(whole(0.9, Amounts::default()))
        };
        assert!(mix(&prep_pair(64), &[None], &s)
            .rough
            .px
            .iter()
            .all(|&v| v == 0.9));
        let s = Settings {
            lowest: -3.0,
            highest: 7.0,
            ..one(whole(0.9, all(1.0)))
        };
        assert!(mix(&prep_pair(64), &[None], &s)
            .rough
            .px
            .iter()
            .all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn the_clamp_holds() {
        let amounts = Amounts {
            brightness: 1.0,
            fine_detail: -1.0,
            height: 1.0,
            edges: -1.0,
            crevices: 1.0,
        };
        let o = mix(
            &prep_pair(256),
            &[None],
            &Settings {
                lowest: 0.04,
                ..one(whole(0.5, amounts))
            },
        );
        let (lo, hi) = o
            .rough
            .px
            .iter()
            .fold((1.0f32, 0.0f32), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(lo >= 0.04 && hi <= 1.0);
        assert_eq!(lo, 0.04, "amounts this large reach the floor");
    }

    #[test]
    fn soften_blurs() {
        let p = prep_pair(256);
        let at = |soften: f32| {
            variance(
                &mix(
                    &p,
                    &[None],
                    &Settings {
                        soften,
                        ..one(whole(0.5, all(0.2)))
                    },
                )
                .rough
                .px,
            )
        };
        assert!(at(4.0) < 0.8 * at(0.0), "{} against {}", at(4.0), at(0.0));
    }

    #[test]
    fn the_same_settings_look_the_same_at_two_sizes() {
        let (a, n) = pair(2048, 2048);
        let big = mix(&prep(&a, &n), &[None], &busy()).rough;
        let big = Rgba32F {
            width: 2048,
            height: 2048,
            px: big.px.iter().map(|&v| [v; 4]).collect(),
        };
        let big = resample(&big, (1024, 1024));
        let (a, n) = (resample(&a, (1024, 1024)), resample(&n, (1024, 1024)));
        let small = mix(&prep(&a, &n), &[None], &busy()).rough;
        let diff: Vec<f32> = big
            .px
            .iter()
            .zip(&small.px)
            .map(|(b, s)| (b[0] - s).abs())
            .collect();
        assert!(variance(&small.px) > 1e-3, "the map is flat");
        // The design's bar is 0.02. Measured 0.00065; one blur tied to texels and not to the width gives 0.0021
        // (Edges), 0.0098 (Fine detail), 0.019 (Crevices) or 0.025 (Height).
        assert!(mean(&diff) < 0.0015, "{}", mean(&diff));
    }

    #[test]
    fn a_tiling_source_gives_a_tiling_map() {
        let (a, n) = pair(512, 512);
        let straight = mix(&prep(&a, &n), &[None], &busy()).rough;
        let rolled = mix(
            &prep(&roll(&a, 256, 256), &roll(&n, 256, 256)),
            &[None],
            &busy(),
        )
        .rough;
        let rolled = Rgba32F {
            width: 512,
            height: 512,
            px: rolled.px.iter().map(|&v| [v; 4]).collect(),
        };
        let back = roll(&rolled, 256, 256);
        let worst = straight
            .px
            .iter()
            .zip(&back.px)
            .map(|(s, b)| (s - b[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(variance(&straight.px) > 1e-3, "the map is flat");
        assert!(worst < 1.0 / 255.0, "{worst}");
    }
}
