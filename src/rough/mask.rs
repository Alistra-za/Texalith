//! A layer's mask: a colour pick measured in Lab, or a grey file.
use super::signals::Prepared;
use crate::from_normal::maps::Gray;
use crate::resample::resample;
use texcore::image::Rgba32F;
use texcore::transfer::srgb_to_linear;

/// CIE Lab (D65, L 0 to 100) of a stored sRGB colour.
pub fn lab(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|v| f64::from(srgb_to_linear(v)));
    let knee = 6.0f64 / 29.0;
    let f = |t: f64| {
        if t > knee.powi(3) {
            t.cbrt()
        } else {
            t / (3.0 * knee * knee) + 4.0 / 29.0
        }
    };
    let x = f((0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047);
    let y = f(0.2126729 * r + 0.7151522 * g + 0.0721750 * b);
    let z = f((0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883);
    [
        (116.0 * y - 16.0) as f32,
        (500.0 * (x - y)) as f32,
        (200.0 * (y - z)) as f32,
    ]
}

/// [`colour`] with the pick already in Lab.
fn colour_lab(p: &Prepared, pick: [f32; 3], tolerance: f32, softness: f32) -> Vec<f32> {
    p.lab
        .iter()
        .map(|t| {
            let d = (0..3).map(|i| (t[i] - pick[i]).powi(2)).sum::<f32>().sqrt();
            if d <= tolerance {
                1.0
            } else if d >= tolerance + softness {
                0.0
            } else {
                let x = (d - tolerance) / softness;
                1.0 - x * x * (3.0 - 2.0 * x)
            }
        })
        .collect()
}

/// 1 within `tolerance` of `rgb` in Lab distance, falling to 0 over `softness` by a smoothstep.
/// A softness of 0 is a hard edge.
pub fn colour(p: &Prepared, rgb: [f32; 3], tolerance: f32, softness: f32) -> Vec<f32> {
    colour_lab(p, lab(rgb), tolerance, softness)
}

/// The plane at `size`, inverted if asked. Row-major, 0 to 1.
pub fn image(plane: &Gray, size: (u32, u32), invert: bool) -> Vec<f32> {
    if plane.px.is_empty() {
        return vec![0.0; size.0 as usize * size.1 as usize];
    }
    if (plane.width, plane.height) == size {
        return plane
            .px
            .iter()
            .map(|&v| {
                let c = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
                if invert {
                    1.0 - c
                } else {
                    c
                }
            })
            .collect();
    }
    let px = plane
        .px
        .iter()
        .map(|&v| [if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }; 4])
        .collect();
    let img = Rgba32F {
        width: plane.width,
        height: plane.height,
        px,
    };
    resample(&img, size)
        .px
        .iter()
        .map(|t| if invert { 1.0 - t[0] } else { t[0] })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::from_normal::maps::Gray;
    use crate::from_normal::master::Edges;
    use crate::rough::signals::{prepare, Prepared};
    use crate::rough::testkit::{flat, no};

    const RED: [f32; 3] = [0.8, 0.2, 0.2];
    const BLUE: [f32; 3] = [0.2, 0.2, 0.8];

    /// 64 x 64: the left half red, the right half blue.
    fn halves() -> Prepared {
        let mut a = flat(64, 64, RED);
        for y in 0..64 {
            for x in 32..64 {
                a.px[y * 64 + x] = [BLUE[0], BLUE[1], BLUE[2], 1.0];
            }
        }
        prepare(&a, None, (64, 64), Edges::DoesNotRepeat, None, &no()).unwrap()
    }

    #[test]
    fn lab_matches_the_reference_values() {
        let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.1);
        assert!(near(lab([1.0, 1.0, 1.0]), [100.0, 0.0, 0.0]));
        assert!(near(lab([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]));
        assert!(near(lab([1.0, 0.0, 0.0]), [53.24, 80.09, 67.20]));
        assert!(near(lab([0.0, 0.0, 1.0]), [32.30, 79.19, -107.86]));
    }

    #[test]
    fn a_colour_mask_is_one_at_the_pick_and_zero_far_away() {
        let m = colour(&halves(), RED, 10.0, 10.0);
        assert_eq!(m.len(), 64 * 64);
        assert!(m[32 * 64 + 4] > 0.99 && m[32 * 64 + 60] < 0.01);
        assert!(m.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn softness_fades_the_mask_between_tolerance_and_tolerance_plus_softness() {
        // A pick 15 Lab units from the red half in L: outside a tolerance of 10, half way through a softness of 10.
        let p = halves();
        let [l, a, b] = lab(RED);
        let at = |tolerance: f32, softness: f32| {
            colour_lab(&p, [l + 15.0, a, b], tolerance, softness)[32 * 64 + 4]
        };
        assert!((at(10.0, 10.0) - 0.5).abs() < 0.02, "{}", at(10.0, 10.0));
        assert_eq!(
            (at(10.0, 4.0), at(16.0, 0.0), at(14.0, 0.0)),
            (0.0, 1.0, 0.0)
        );
    }

    #[test]
    fn softness_zero_is_a_hard_edge() {
        let m = colour(&halves(), RED, 10.0, 0.0);
        assert!(m.iter().all(|&v| v == 0.0 || v == 1.0));
        assert!(m.contains(&0.0) && m.contains(&1.0));
    }

    #[test]
    fn a_pick_matching_nothing_gives_an_empty_mask() {
        assert!(colour(&halves(), [0.2, 0.8, 0.2], 10.0, 10.0)
            .iter()
            .all(|&v| v == 0.0));
    }

    #[test]
    fn prepared_lab_is_the_blurred_albedo() {
        let p = prepare(
            &flat(32, 32, RED),
            None,
            (32, 32),
            Edges::Repeats,
            None,
            &no(),
        )
        .unwrap();
        let want = lab(RED);
        assert!(p
            .lab
            .iter()
            .all(|t| t.iter().zip(want).all(|(x, y)| (x - y).abs() < 0.1)));
        // Blurred by 1 texel at a width of 680: one odd texel moves its own Lab, by less than it would alone.
        let mut a = flat(680, 8, RED);
        a.px[4 * 680 + 340] = [BLUE[0], BLUE[1], BLUE[2], 1.0];
        let p = prepare(&a, None, (680, 8), Edges::Repeats, None, &no()).unwrap();
        let moved = |t: [f32; 3]| {
            t.iter()
                .zip(want)
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f32>()
                .sqrt()
        };
        let (own, alone) = (moved(p.lab[4 * 680 + 340]), moved(lab(BLUE)));
        assert!(own > 1.0 && own < 0.5 * alone, "{own} against {alone}");
    }

    #[test]
    fn an_image_mask_is_resampled_and_inverted() {
        let plane = Gray {
            width: 2,
            height: 2,
            px: vec![0.0, 1.0, 0.0, 1.0],
        };
        let m = image(&plane, (4, 4), true);
        assert_eq!(m.len(), 16);
        assert!((0..4).all(|y| m[y * 4] > 0.9 && m[y * 4 + 3] < 0.1));
        let m = image(&plane, (4, 4), false);
        assert!((0..4).all(|y| m[y * 4] < 0.1 && m[y * 4 + 3] > 0.9));
    }

    #[test]
    fn an_image_mask_stays_between_0_and_1() {
        let plane = Gray {
            width: 2,
            height: 1,
            px: vec![f32::NAN, 7.0],
        };
        assert_eq!(image(&plane, (2, 1), false), vec![0.0, 1.0]);
        assert_eq!(image(&plane, (2, 1), true), vec![1.0, 0.0]);
    }

    #[test]
    fn image_mask_native_matches_resized_on_nan_and_inf() {
        let plane = Gray {
            width: 2,
            height: 2,
            px: vec![f32::NAN, f32::INFINITY, -5.0, 0.5],
        };
        assert_eq!(image(&plane, (2, 2), false), vec![0.0, 1.0, 0.0, 0.5]);
        assert_eq!(image(&plane, (2, 2), true), vec![1.0, 0.0, 1.0, 0.5]);
        // Resizing 2x2 -> 2x2 goes through the same rule; verify 4x4 top-left/top-right stay finite in [0,1].
        let resized = image(&plane, (4, 4), false);
        assert!(resized
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    }
}
