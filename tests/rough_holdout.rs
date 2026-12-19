//! The design's checks 1 and 2 on the owner's Skyrim PBR sets (`ROUGH_TESTDATA`, not redistributable). The sets and
//! their order are the rows of the Python run's CSV (`ROUGH_SPEC_BARS`), so both sides score the same sets.
//!
//! ```text
//! ROUGH_TESTDATA="B:/testdata/textures-10k" \
//! ROUGH_SPEC_BARS="research_notes/Roughness generation/signal_study/spec_bars.csv" \
//! cargo test --offline --locked --release --test rough_holdout -- --ignored --nocapture
//! ```
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;
use texalith::from_normal::master::{Edges, Green};
use texalith::rough::mix::mix;
use texalith::rough::signals::prepare;
use texalith::rough::{Layer, Mask, Settings, DARK_RECESSED};
use texcore::image::Rgba32F;

/// One texel in this many is scored. 17 shares no factor with a power-of-two width, so the picks do not line up in
/// columns.
const STRIDE: usize = 17;

struct Scored {
    /// Check 1: R2 on the test texels of this set's own least-squares fit.
    r2: f64,
    /// The Python run's R2 for the same set.
    python_r2: f64,
    /// Check 2, held-out rows only: RMSE of the preset at the true mean, and of a flat map at that mean.
    preset: Option<(f64, f64)>,
}

fn env(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var(name)
            .unwrap_or_else(|_| panic!("set {name}; see the top of tests/rough_holdout.rs")),
    )
}

/// The `set` and `R2_five` columns. A set's path may hold commas, so the four numbers are split off the right.
fn rows() -> Vec<(String, f64)> {
    let text = std::fs::read_to_string(env("ROUGH_SPEC_BARS")).expect("the Python run's CSV");
    text.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let parts: Vec<&str> = l.trim_end().rsplitn(5, ',').collect();
            let set = parts[4]
                .trim_matches('"')
                .replace("\"\"", "\"")
                .replace('\\', "/");
            (set, parts[3].parse().expect("R2_five"))
        })
        .collect()
}

fn load(base: &Path, suffix: &str) -> Result<Rgba32F, String> {
    let mut name = base.file_name().ok_or("no file name")?.to_os_string();
    name.push(suffix);
    texcore::load::load_image(&base.with_file_name(name))
        .map(|(img, _)| img)
        .map_err(|e| e.to_string())
}

/// `a x = b` for a symmetric 5 × 5 `a`, by elimination with pivoting. A signal with no range gives a zero row and
/// column; the small ridge keeps that solvable and leaves its amount at 0.
fn solve(mut a: [[f64; 5]; 5], mut b: [f64; 5]) -> [f64; 5] {
    let ridge = 1e-9 * (0..5).map(|i| a[i][i]).sum::<f64>().max(1e-12);
    (0..5).for_each(|i| a[i][i] += ridge);
    for col in 0..5 {
        let pivot = (col..5)
            .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
            .unwrap();
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..5 {
            let f = a[row][col] / a[col][col];
            (col..5).for_each(|k| a[row][k] -= f * a[col][k]);
            b[row] -= f * b[col];
        }
    }
    let mut x = [0.0; 5];
    for row in (0..5).rev() {
        x[row] = (b[row] - (row + 1..5).map(|k| a[row][k] * x[k]).sum::<f64>()) / a[row][row];
    }
    x
}

fn score(root: &Path, set: &str, python_r2: f64, held_out: bool) -> Result<Scored, String> {
    let base = root.join(set);
    let (albedo, normal, rmaos) = (
        load(&base, ".png")?,
        load(&base, "_n.png")?,
        load(&base, "_rmaos.png")?,
    );
    let size = (albedo.width, albedo.height);
    if (normal.width, normal.height) != size || (rmaos.width, rmaos.height) != size {
        return Err("the three files differ in size".into());
    }
    let p = prepare(
        &albedo,
        Some(&normal),
        size,
        Edges::Repeats,
        Some(Green::Directx),
        &AtomicBool::new(false),
    )?;
    let rough: Vec<f64> = rmaos.px.iter().map(|t| f64::from(t[0])).collect();
    let n = rough.len() as f64;
    let mean = rough.iter().sum::<f64>() / n;
    let signal_mean: Vec<f64> = p
        .signals
        .iter()
        .map(|s| s.iter().map(|&v| f64::from(v)).sum::<f64>() / n)
        .collect();
    // Check 1: fit on the even picks, score on the odd ones.
    let picks: Vec<usize> = (0..rough.len()).step_by(STRIDE).collect();
    let row = |i: usize| -> [f64; 5] {
        std::array::from_fn(|k| f64::from(p.signals[k][i]) - signal_mean[k])
    };
    let (mut ata, mut atb) = ([[0.0; 5]; 5], [0.0; 5]);
    for &i in picks.iter().step_by(2) {
        let (x, y) = (row(i), rough[i] - mean);
        for a in 0..5 {
            atb[a] += x[a] * y;
            (0..5).for_each(|b| ata[a][b] += x[a] * x[b]);
        }
    }
    let fit = solve(ata, atb);
    let (mut sse, mut sst) = (0.0, 0.0);
    for &i in picks.iter().skip(1).step_by(2) {
        let (x, y) = (row(i), rough[i] - mean);
        sse += (y - (0..5).map(|k| fit[k] * x[k]).sum::<f64>()).powi(2);
        sst += y * y;
    }
    // Check 2: the preset at the set's true mean against a flat map at that mean, over every texel.
    let preset = held_out.then(|| {
        let s = Settings {
            layers: vec![Layer {
                mask: Mask::Whole,
                base: mean as f32,
                amounts: DARK_RECESSED,
            }],
            ..Settings::default()
        };
        let out = mix(&p, &[None], &s).rough;
        let rmse = |f: &dyn Fn(usize) -> f64| {
            ((0..rough.len())
                .map(|i| (f(i) - rough[i]).powi(2))
                .sum::<f64>()
                / n)
                .sqrt()
        };
        (rmse(&|i| f64::from(out.px[i])), rmse(&|_| mean))
    });
    Ok(Scored {
        r2: 1.0 - sse / sst.max(1e-300),
        python_r2,
        preset,
    })
}

/// Every row scored once, for both tests. Sets that would not load are printed and left out.
fn scored() -> &'static [Scored] {
    static ALL: OnceLock<Vec<Scored>> = OnceLock::new();
    ALL.get_or_init(|| {
        let (root, rows) = (env("ROUGH_TESTDATA"), rows());
        let done: Vec<Result<Scored, String>> = rows
            .par_iter()
            .enumerate()
            .map(|(i, (set, r2))| {
                score(&root, set, *r2, i % 2 == 1).map_err(|e| format!("{set}: {e}"))
            })
            .collect();
        let failed: Vec<&String> = done.iter().filter_map(|r| r.as_ref().err()).collect();
        println!(
            "{} rows in the CSV, {} sets would not load",
            rows.len(),
            failed.len()
        );
        failed.iter().take(20).for_each(|e| println!("  {e}"));
        done.into_iter().flatten().collect()
    })
}

fn median(mut v: Vec<f64>) -> f64 {
    assert!(!v.is_empty(), "no sets were scored");
    v.sort_by(f64::total_cmp);
    (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.0
}

#[test]
#[ignore = "needs ROUGH_TESTDATA, the owner's Skyrim PBR sets"]
fn the_five_signals_explain_what_the_study_measured() {
    let all = scored();
    let median_r2 = median(all.iter().map(|s| s.r2).collect());
    let python = median(all.iter().map(|s| s.python_r2).collect());
    let apart = median(all.iter().map(|s| (s.r2 - s.python_r2).abs()).collect());
    println!("check 1: {} sets, median R2 {median_r2:.3} (Python on the same sets {python:.3}); median gap per set {apart:.3}", all.len());
    assert!(all.len() >= 2000, "only {} sets were scored", all.len());
    assert!(
        (median_r2 - 0.40).abs() <= 0.05,
        "median R2 {median_r2}, Python 0.40"
    );
}

#[test]
#[ignore = "needs ROUGH_TESTDATA, the owner's Skyrim PBR sets"]
fn the_preset_beats_a_flat_map_on_held_out_sets() {
    let held: Vec<(f64, f64)> = scored().iter().filter_map(|s| s.preset).collect();
    let share_beating_flat = held.iter().filter(|(preset, flat)| preset < flat).count() as f64
        / held.len().max(1) as f64;
    let (preset, flat) = (
        median(held.iter().map(|h| h.0).collect()),
        median(held.iter().map(|h| h.1).collect()),
    );
    println!("check 2: {} held-out sets, the preset beats flat on {share_beating_flat:.3}; median RMSE {preset:.4} against flat {flat:.4}", held.len());
    assert!(
        held.len() >= 1000,
        "only {} held-out sets were scored",
        held.len()
    );
    assert!(
        share_beating_flat >= 0.60,
        "beats flat on {share_beating_flat}, Python 0.66"
    );
}
