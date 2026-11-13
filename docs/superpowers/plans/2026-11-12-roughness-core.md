# Roughness Core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A library module, `src\rough\`, that makes a roughness map from an albedo, an optional normal and a list of layers, proven against the design's validation checks 1 to 5.

**Architecture:** `prepare` turns the inputs into five normalised signals and a blurred Lab image at the output size; it is the slow step and depends only on the inputs. `mix` turns those plus the layer settings into the map; it is the fast step a slider drag repeats. A new `MapKind::Roughness` and a file writer record the recipe. No UI in this plan.

**Tech Stack:** Rust, edition 2021, rayon, the pinned Tessalith `engine` (`Rgba32F`, `load_image`, `ops::srgb_to_linear`). No new crate.

**Spec:** `docs\superpowers\specs\2026-11-12-roughness-layers-design.md`. This is plan 1 of 2. Plan 2 (the tab, the preview, Save, the Guide and the changelog) is written after this one is executed, against the interfaces it leaves.

**Status:** executed 2026-11-12. Where the code and this text differ, the code is right. `settings_json` also takes the `Prepared`, which carries the master's report; marker numbers are not rounded to 4 places; the test pattern in `testkit.rs` has six octaves; `maps::blur` runs in parallel.

## Global Constraints

- Tessalith stays pinned at rev `10877c467f0d515dd8c89439f2671310a9827d32`. No change to `render3d`.
- No new crate.
- Never edit `F:\ai\dds`. `git -C F:\ai\dds\converter status --short --untracked-files=no` must stay empty.
- `B:\testdata` must not be redistributed, copied into the repo or committed.
- Do not commit or push. The owner commits when they ask for it. Each task ends with a checkpoint, not a commit.
- No GPU test and no Texalith launch while `toolbag.exe` runs. The whole suite includes `tests\bundle.rs`, a GPU test: run `Get-Process toolbag` first and skip the whole-suite run if it is there.
- Output ceiling: 4096 on the longest side (`from_normal::MAX_SIZE`).
- A layer is `value = Base + 0.25 × Σ amount × signal`, amounts from -1 to +1.
- Blur widths at a width of 1024: fine detail 4, height 32, crevices 6, colour mask 1.5, edges 1. They scale with the width.
- Tests: `cargo test --offline --locked --lib -- rough::`. Lint: `cargo clippy --offline --locked --all-targets -- -D warnings`.
- Scan every changed file for NUL bytes before calling a task done.

## Review Focus

Inputs the spec implies and a person will feed in. Each has a test in the task named.

1. An albedo that is not a power of two (1000 × 600) with a normal of another size: the output is the albedo's size. Task 2, `sizes_follow_the_albedo`.
2. A flat-colour albedo: every colour signal is 0, the map is flat at Base, nothing is NaN. Task 2, `a_signal_with_no_range_is_zero`.
3. A colour mask that selects nothing: the layer changes nothing and no mean divides by zero. Task 4, `an_empty_mask_changes_nothing`.
4. NaN or infinite texels in the albedo (EXR sources): read as 0, the output is finite. Task 2, `non_finite_texels_read_as_zero`.
5. Lowest above Highest: the two are swapped, not applied as an empty range. Task 4, `lowest_above_highest_is_swapped`.

## File Structure

| File | Holds |
|---|---|
| `src\rough\mod.rs` | `Amounts`, `Mask`, `Layer`, `Settings`, `DARK_RECESSED`, `SCALE`, `out_size` |
| `src\rough\signals.rs` | `Prepared`, `prepare`, `normalise` |
| `src\rough\mask.rs` | `lab`, `colour`, `image` |
| `src\rough\mix.rs` | `Output`, `mix` |
| `src\rough\files.rs` | `out_name`, `settings_json`, `rough_png` |
| `src\rough\testkit.rs` | `#[cfg(test)]` fixtures shared by the tests above |
| `tests\rough_holdout.rs` | Ignored tests for checks 1 and 2 on `B:\testdata` |
| `src\from_normal\maps.rs` | `blur` becomes `pub(crate)` |
| `src\marker.rs`, `src\from_normal\files.rs`, `src\from_normal\settings.rs`, `src\view2d.rs`, `src\tab.rs` | A `Roughness` arm in each exhaustive `MapKind` match |

---

### Task 1: The settings model, the map kind and the file writer

**Files:**
- Create: `src\rough\mod.rs`, `src\rough\files.rs`
- Modify: `src\lib.rs` (add `pub mod rough;`), `src\marker.rs:11` (`MapKind::Roughness`), every exhaustive `MapKind` match the compiler reports

**Interfaces:**
- Consumes: `from_normal::files::{Source, gray_png}`, `from_normal::maps::Gray`, `marker::MapKind`.
- Produces:

```rust
// src\rough\mod.rs
pub const SCALE: f32 = 0.25;
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Amounts { pub brightness: f32, pub fine_detail: f32, pub height: f32, pub edges: f32, pub crevices: f32 }
impl Amounts { pub fn array(&self) -> [f32; 5] } // in the field order above, which is also the signal order
pub const DARK_RECESSED: Amounts = Amounts { brightness: -0.15, fine_detail: 0.0, height: 0.0, edges: -0.07, crevices: 0.07 };
#[derive(Debug, Clone, PartialEq)]
pub enum Mask {
    Whole,
    /// `rgb` is a stored sRGB colour, 0 to 1. Tolerance and softness are Lab distances, 0 to 50.
    Colour { rgb: [f32; 3], tolerance: f32, softness: f32 },
    /// A grey file. `metal`: plan 2 binds it as metal in the 3D preview.
    Image { invert: bool, metal: bool },
}
#[derive(Debug, Clone, PartialEq)]
pub struct Layer { pub mask: Mask, pub base: f32, pub amounts: Amounts }
/// `layers[0]` is the top. The last layer is the bottom and its mask is `Whole`.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings { pub layers: Vec<Layer>, pub soften: f32, pub lowest: f32, pub highest: f32 }
impl Default for Settings // one Whole layer, base 0.6, amounts 0; soften 0, lowest 0, highest 1
/// `albedo` halved (both sides, rounding down, at least 1) until the longer side is `max_long` or less.
pub fn out_size(albedo: (u32, u32), max_long: u32) -> (u32, u32)

// src\rough\files.rs
pub fn out_name(base: &str) -> String // "{base}_roughness.png"
/// `planes[i]` is the mask file of `layers[i]`, for `Mask::Image` layers.
pub fn settings_json(s: &Settings, normal: Option<&Source>, planes: &[Option<&Source>]) -> serde_json::Value
pub fn rough_png(g: &Gray, albedo: &Source, settings: serde_json::Value) -> Vec<u8>
```

- [ ] **Step 1: Write the failing tests** in `src\rough\mod.rs` and `src\rough\files.rs`:

```rust
#[test] fn a_new_recipe_is_one_flat_layer() {
    let s = Settings::default();
    assert_eq!(s.layers, vec![Layer { mask: Mask::Whole, base: 0.6, amounts: Amounts::default() }]);
    assert_eq!((s.soften, s.lowest, s.highest), (0.0, 0.0, 1.0));
}
#[test] fn the_preset_is_the_fitted_one() {
    assert_eq!(DARK_RECESSED.array(), [-0.15, 0.0, 0.0, -0.07, 0.07]);
}
#[test] fn the_output_is_the_albedo_halved_to_fit() {
    assert_eq!(out_size((1000, 600), 4096), (1000, 600));
    assert_eq!(out_size((8192, 4096), 4096), (4096, 2048));
    assert_eq!(out_size((5000, 3), 4096), (2500, 1));
    assert_eq!(out_size((4096, 4096), 1024), (1024, 1024));
}
#[test] fn the_file_is_named_for_the_albedo() { assert_eq!(out_name("rock"), "rock_roughness.png"); }
#[test] fn the_marker_holds_the_whole_recipe() {
    // two layers: Colour on top with DARK_RECESSED, Whole below; a normal source; soften 2, lowest 0.04
    // write rough_png, read it back with marker::read
    assert_eq!(m.kind, MapKind::Roughness);
    assert_eq!(m.source_sha256, albedo.sha256);
    let j = &m.settings;
    assert_eq!(j["normal"]["sha256"], normal.sha256);
    assert_eq!(j["layers"][0]["mask"]["kind"], "colour");
    assert_eq!(j["layers"][0]["mask"]["tolerance"], 10.0);
    assert_eq!(j["layers"][0]["amounts"]["brightness"], -0.15);
    assert_eq!(j["layers"][1]["mask"]["kind"], "whole");
    assert_eq!(j["layers"][1]["base"], 0.6);
    assert_eq!((j["soften"].as_f64(), j["lowest"].as_f64()), (Some(2.0), Some(0.04)));
}
#[test] fn the_same_recipe_gives_the_same_bytes() { /* rough_png twice, assert_eq on the Vec<u8> */ }
```

An `Image` layer's JSON mask is `{"kind": "image", "invert": .., "metal": .., "file": {"path": .., "sha256": ..}}`. Every f32 setting (base, amounts, tolerance, softness, soften, lowest, highest, the picked colour) is written as an f64 rounded to 4 places, so `-0.15` and `0.6` compare equal.

- [ ] **Step 2: Run** `cargo test --offline --locked --lib -- rough::`. Expected: fails to compile, `rough` not found.
- [ ] **Step 3: Implement** the items in the Interfaces block. Add `Roughness` to `MapKind` and to each match the compiler reports: `from_normal\files.rs:29` and `from_normal\settings.rs:37,108` join the existing `unreachable!` arm; `view2d::name` returns "Roughness"; `view2d.rs:46` and `tab.rs:243` follow their neighbours.
- [ ] **Step 4: Run** the tests. Expected: 6 pass. Check `Get-Process toolbag` finds nothing, then run the whole suite once (`cargo test --offline --locked --no-fail-fast -- --test-threads=2`) to show the new kind broke nothing: 385 passed before this task.
- [ ] **Step 5: Checkpoint.** Clippy clean, NUL scan clean. No commit.

### Task 2: The five signals

**Files:**
- Create: `src\rough\signals.rs`, `src\rough\testkit.rs`
- Modify: `src\from_normal\maps.rs:87` (`fn blur` becomes `pub(crate) fn blur`)

**Interfaces:**
- Consumes: `maps::blur(h: &[f64], w: usize, hgt: usize, sigma: f64, wrap: bool) -> Vec<f64>`, `master::build(&Rgba32F, &Kind::Normal, &MasterOpts, &AtomicBool)`, `maps::curvature(&Master, &CurvatureOpts)`, `from_normal::sizes`, `resample::resample`.
- Produces:

```rust
pub struct Prepared {
    pub size: (u32, u32),
    pub wrap: bool,
    /// Brightness, fine detail, height, edges, crevices: normalised, row-major at `size`.
    pub signals: [Vec<f32>; 5],
    /// Lab of the albedo blurred at width/680, for colour masks.
    pub lab: Vec<[f32; 3]>,
    pub has_normal: bool,
}
/// `Err` only when cancelled or when the master refuses the normal; the message is for the status line.
/// `green`: `None` lets the master guess, as on the Material tab.
pub fn prepare(albedo: &Rgba32F, normal: Option<&Rgba32F>, size: (u32, u32), edges: Edges, green: Option<Green>, cancel: &AtomicBool) -> Result<Prepared, String>
/// Subtract the midpoint of the 5th and 95th percentiles, divide by half their range, clamp to ±2.
/// A range under 1e-6 gives all zeros.
pub fn normalise(v: &mut [f32])

// testkit.rs, #[cfg(test)]
/// A tiling pair with a broad and a fine component, so a wrong blur width changes the result.
/// Albedo grey = 0.5 + 0.25·sin(2π·3x/w)·cos(2π·2y/h) + 0.1·sin(2π·43x/w)·cos(2π·41y/h).
/// Normal from the height (4·sin(2π·2x/w)·sin(2π·3y/h) + 0.5·sin(2π·43x/w)·sin(2π·41y/h)) texels at w = 1024,
/// scaled with w. DirectX green. Use sides of 256 or more where the pattern matters: 43 cycles alias below 128.
pub fn pair(w: u32, h: u32) -> (Rgba32F, Rgba32F)
pub fn flat(w: u32, h: u32, rgb: [f32; 3]) -> Rgba32F
/// Pearson's r.
pub fn corr(a: &[f32], b: &[f32]) -> f32
/// An `AtomicBool` that is not set.
pub fn no() -> AtomicBool
```

How each raw signal is made, before `normalise` (W is the output width, M the master's width):

| Signal | Raw value |
|---|---|
| Brightness | `0.2126 R + 0.7152 G + 0.0722 B` of the stored albedo at `size` |
| Fine detail | Brightness minus `blur(brightness, W/256)` |
| Height | `h − blur(h, M/32)` on `Master.h` |
| Edges | `curvature(m, CurvatureOpts { line_texels: (M/1024).max(0.5), contrast: 1.0 }) − 0.5` |
| Crevices | `max(blur(h, M/170.67) − h, 0)` |

- The albedo is resampled to `size` first; a non-finite channel reads as 0.
- The master is built with `MasterOpts { size: L, edges, green, ..Default::default() }`, where L is the largest of `sizes(normal's size)` that is at most `size`'s longer side rounded up to a power of two, or the smallest offered size when none is. The three shape fields are packed into one `Rgba32F` (R, G, B) and resampled to `size` in one call.
- Blurs wrap when `edges` is `Repeats`.
- `green` goes straight into `MasterOpts.green`.
- Without a normal the three shape signals are all 0 and `has_normal` is false.
- `lab` uses `mask::lab` from Task 3. Until then, fill it with zeros and leave a failing test in Task 3 to replace it.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn normalise_centres_on_the_midpoint_then_clamps() {
    let mut v: Vec<f32> = (0..=100).map(|i| i as f32).collect(); // p05 = 5, p95 = 95
    normalise(&mut v);
    assert!((v[50]).abs() < 1e-5 && (v[95] - 1.0).abs() < 1e-5 && (v[5] + 1.0).abs() < 1e-5);
    let mut spike = vec![0.0f32; 1000]; spike.extend([0.0, 1.0].repeat(100)); spike.push(1e6);
    normalise(&mut spike);
    assert_eq!(spike.last(), Some(&2.0));
}
#[test] fn a_signal_with_no_range_is_zero() {
    let p = prepare(&flat(64, 64, [0.4, 0.3, 0.2]), None, (64, 64), Edges::Repeats, None, &no()).unwrap();
    assert!(p.signals.iter().all(|s| s.iter().all(|&v| v == 0.0)));
    assert!(!p.has_normal);
}
#[test] fn sizes_follow_the_albedo() {
    let (a, _) = pair(1000, 600); let (_, n) = pair(512, 512);
    let p = prepare(&a, Some(&n), (1000, 600), Edges::DoesNotRepeat, None, &no()).unwrap();
    assert_eq!(p.size, (1000, 600));
    assert!(p.signals.iter().all(|s| s.len() == 600_000) && p.lab.len() == 600_000);
    assert!(p.signals[2].iter().any(|&v| v != 0.0)); // the height came through
}
#[test] fn non_finite_texels_read_as_zero() {
    let (mut a, n) = pair(64, 64); a.px[10] = [f32::NAN, f32::INFINITY, 0.5, 1.0];
    let p = prepare(&a, Some(&n), (64, 64), Edges::Repeats, None, &no()).unwrap();
    assert!(p.signals.iter().flatten().all(|v| v.is_finite()));
}
#[test] fn brightness_follows_the_albedo_and_crevices_sit_in_the_low_parts() {
    let (a, n) = pair(256, 256);
    let p = prepare(&a, Some(&n), (256, 256), Edges::Repeats, None, &no()).unwrap();
    // corr(a, b) is Pearson's r over all texels
    assert!(corr(&p.signals[0], &a.px.iter().map(|t| t[0]).collect::<Vec<_>>()) > 0.99);
    assert!(corr(&p.signals[2], &p.signals[4]) < -0.3); // crevices sit where the height is low
}
#[test] fn a_cancelled_prepare_stops() { /* cancel set before the call: Err */ }
```

- [ ] **Step 2: Run.** Expected: fails to compile, `prepare` not found.
- [ ] **Step 3: Implement** `normalise`, `prepare` and the testkit. Percentiles: copy the slice, `select_nth_unstable_by` at index `(n − 1) * 5 / 100` and `(n − 1) * 95 / 100` (integer arithmetic).
- [ ] **Step 4: Run.** Expected: 6 pass, and the Task 1 tests still pass.
- [ ] **Step 5: Checkpoint.** Clippy, NUL scan.

### Task 3: Masks

**Files:**
- Create: `src\rough\mask.rs`
- Modify: `src\rough\signals.rs` (fill `Prepared.lab`)

**Interfaces:**
- Consumes: `engine::ops::srgb_to_linear`, `Prepared`, `maps::Gray`, `resample::resample`.
- Produces:

```rust
/// CIE Lab (D65, L 0 to 100) of a stored sRGB colour.
pub fn lab(rgb: [f32; 3]) -> [f32; 3]
/// 1 within `tolerance` of `rgb` in Lab distance, falling to 0 over `softness` by a smoothstep.
/// A softness of 0 is a hard edge.
pub fn colour(p: &Prepared, rgb: [f32; 3], tolerance: f32, softness: f32) -> Vec<f32>
/// The plane at `size`, inverted if asked. Row-major, 0 to 1.
pub fn image(plane: &Gray, size: (u32, u32), invert: bool) -> Vec<f32>
```

`Prepared.lab` is `lab` of the albedo after each stored channel is blurred at W/680.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test] fn lab_matches_the_reference_values() {
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.1);
    assert!(near(lab([1.0, 1.0, 1.0]), [100.0, 0.0, 0.0]));
    assert!(near(lab([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]));
    assert!(near(lab([1.0, 0.0, 0.0]), [53.24, 80.09, 67.20]));
    assert!(near(lab([0.0, 0.0, 1.0]), [32.30, 79.19, -107.86]));
}
#[test] fn a_colour_mask_is_one_at_the_pick_and_zero_far_away() {
    // albedo: left half [0.8, 0.2, 0.2], right half [0.2, 0.2, 0.8], 64 x 64
    let m = colour(&p, [0.8, 0.2, 0.2], 10.0, 10.0);
    assert!(m[32 * 64 + 4] > 0.99 && m[32 * 64 + 60] < 0.01);
    assert!(m.iter().all(|v| (0.0..=1.0).contains(v)));
}
#[test] fn softness_zero_is_a_hard_edge() { /* every value is exactly 0 or 1 */ }
#[test] fn a_pick_matching_nothing_gives_an_empty_mask() { /* green pick on the red/blue albedo: all 0 */ }
#[test] fn prepared_lab_is_the_blurred_albedo() {
    // prepare(flat(32, 32, [0.8, 0.2, 0.2]), None, ..): every p.lab texel is within 0.1 of lab([0.8, 0.2, 0.2])
}
#[test] fn an_image_mask_is_resampled_and_inverted() {
    // 2 x 2 plane [0, 1, 0, 1] to (4, 4), invert: left columns near 1, right near 0, len 16
}
```

- [ ] **Step 2: Run.** Expected: fails to compile.
- [ ] **Step 3: Implement.** sRGB to linear with `engine::ops::srgb_to_linear`, linear to XYZ with the sRGB D65 matrix, XYZ to Lab with white (0.95047, 1.0, 1.08883).
- [ ] **Step 4: Run.** Expected: 6 pass; Tasks 1 and 2 still pass.
- [ ] **Step 5: Checkpoint.**

### Task 4: The mix

**Files:**
- Create: `src\rough\mix.rs`

**Interfaces:**
- Consumes: `Prepared`, `Settings`, `Layer`, `Mask`, `SCALE`, `mask::{colour, image}`, `maps::{blur, Gray}`.
- Produces:

```rust
pub struct Output {
    pub rough: Gray,
    /// One mask per layer, in `settings.layers` order, for Show mask.
    pub masks: Vec<Vec<f32>>,
    pub mean: f32,
    pub p05: f32,
    pub p95: f32,
}
/// `planes[i]` is the mask image of `layers[i]`; an `Image` layer with no plane has an empty mask.
pub fn mix(p: &Prepared, planes: &[Option<&Gray>], s: &Settings) -> Output
```

The algorithm, which the signature does not determine:

```text
out = 0 everywhere
for each layer from the bottom (last) to the top (first):
    m      = the layer's mask (Whole: all 1)
    w      = sum of m
    for each of the 5 signals: mean_k = sum(m × signal_k) / w, or 0 when w < 1e-6
    value  = base + SCALE × Σ_k amount_k × (signal_k − mean_k)
    out    = out × (1 − m) + value × m
if soften > 0: out = blur(out, soften × W / 1024, wrap)
(lo, hi) = (min(lowest, highest), max(lowest, highest)), each clamped to 0..1
out = clamp(out, lo, hi)
```

Run the per-texel loops with rayon. `mean`, `p05` and `p95` are of the final map.

- [ ] **Step 1: Write the failing tests** (fixtures from `testkit`; `one(layer)` builds a one-layer `Settings`):

```rust
#[test] fn a_layer_with_no_amounts_is_flat_at_base() { /* every texel == 0.6 exactly; mean 0.6 */ }
#[test] fn base_is_the_mean_under_the_mask() {
    // one Whole layer, base 0.5, amounts all 0.2 (small enough that nothing reaches the 0-to-1 clamp): |out.mean - 0.5| < 1e-3
}
#[test] fn an_amount_of_one_moves_the_bright_end_by_a_quarter() {
    // one Whole layer, base 0.5, brightness 1.0. At the texel where signals[0] is nearest 1.0:
    // |value - (0.5 + 0.25 × (1.0 - mean of signals[0]))| < 1e-3
}
#[test] fn a_negative_amount_inverts_the_pattern() { /* brightness -1 vs +1: (a - 0.5) == -(b - 0.5) within 1e-5 */ }
#[test] fn the_top_layer_covers_by_its_mask() {
    // bottom base 0.2; top Image mask (left half 1, right half 0) base 0.9: left texels 0.9, right 0.2
}
#[test] fn an_empty_mask_changes_nothing() {
    // top Colour layer whose pick matches nothing, base 0.9, amounts 1: output equals the bottom layer alone, all finite
}
#[test] fn an_image_layer_without_a_file_changes_nothing() { /* planes = [None, None] */ }
#[test] fn lowest_above_highest_is_swapped() { /* lowest 0.7, highest 0.3, base 0.9: every texel == 0.7 */ }
#[test] fn the_clamp_holds() { /* amounts ±1 on all five, lowest 0.04: min >= 0.04, max <= 1.0 */ }
#[test] fn soften_blurs() { /* variance with soften 4 < variance with soften 0 */ }
#[test] fn the_same_settings_look_the_same_at_two_sizes() { // check 3
    // pair(2048, 2048) prepared and mixed at 2048, then area-resampled to 1024;
    // pair(2048, 2048) resampled to 1024, prepared and mixed at 1024.
    // Settings: one Whole layer, base 0.5, amounts [0.5, 0.5, 0.5, -0.5, 0.5], soften 1.
    // mean absolute difference < 0.02
}
#[test] fn a_tiling_source_gives_a_tiling_map() { // check 4
    // pair(512, 512), Edges::Repeats, same settings. Roll albedo and normal by (256, 256), mix, roll the output back:
    // max absolute difference < 1.0 / 255.0
}
```

- [ ] **Step 2: Run.** Expected: fails to compile.
- [ ] **Step 3: Implement** `mix`.
- [ ] **Step 4: Run.** Expected: 12 pass; Tasks 1 to 3 still pass. If check 3 or check 4 fails, the cause is a blur width tied to texels and not to the width, or a blur that does not wrap. Fix the signal, do not loosen the bound.
- [ ] **Step 5: Checkpoint.**

### Task 5: Checks 1 and 2 on the Skyrim sets

**Files:**
- Create: `tests\rough_holdout.rs`
- Modify: `research_notes\Roughness generation\skyrim_study.md` (append the results; this folder is git-ignored)

**Interfaces:**
- Consumes: `rough::signals::prepare`, `rough::mix::mix`, `rough::{Settings, Layer, Mask, DARK_RECESSED, SCALE}`, `engine::load::load_image`.
- Produces: two ignored tests. Nothing later depends on them.

A set is a base path with `<base>.png`, `<base>_n.png` and `<base>_rmaos.png` under the folder in the `ROUGH_TESTDATA` environment variable. Authored roughness is the red channel of `_rmaos`. The sets and their order come from the Python run, not from a new walk: the `set` column of the CSV named by `ROUGH_SPEC_BARS` (`research_notes\Roughness generation\signal_study\spec_bars.csv`, 2,270 data rows, paths relative to the test data folder). Check 1 uses every row. Check 2 uses data rows 1, 3, 5, ... counting from 0, which are the sets the Python preset was not fitted on. Both call `prepare` with `Some(Green::Directx)`, as the Python reference assumed. The Python reference for both tests is `research_notes\Roughness generation\signal_study\spec_bars.py`.

- [ ] **Step 1: Write the two tests:**

```rust
#[test]
#[ignore = "needs ROUGH_TESTDATA, the owner's Skyrim PBR sets"]
fn the_five_signals_explain_what_the_study_measured() { // check 1
    // Per set: prepare at the set's own size with Edges::Repeats. Take every 16th texel; even ones train, odd ones test.
    // Least squares of (roughness − its mean) on the five signals, each minus its own mean (5 × 5 normal equations).
    // R2 on the test texels. Print the median and the count.
    assert!((median_r2 - 0.40).abs() <= 0.05, "median R2 {median_r2}, Python 0.40");
}

#[test]
#[ignore = "needs ROUGH_TESTDATA, the owner's Skyrim PBR sets"]
fn the_preset_beats_a_flat_map_on_held_out_sets() { // check 2
    // The held-out rows. Settings: one Whole layer, base = the set's true mean roughness,
    // amounts DARK_RECESSED. RMSE of mix().rough against the authored roughness, and RMSE of a flat map at that mean.
    // Print the share that beat flat, both median RMSEs and the count.
    assert!(share_beating_flat >= 0.60, "beats flat on {share_beating_flat}, Python 0.66");
}
```

Run the sets with rayon. A set that fails to load is counted and printed, not a panic.

- [ ] **Step 2: Run both:**

```bash
ROUGH_TESTDATA="B:/testdata/textures-10k" ROUGH_SPEC_BARS="research_notes/Roughness generation/signal_study/spec_bars.csv" cargo test --offline --locked --release --test rough_holdout -- --ignored --nocapture
```

Expected: both pass, about 2,270 sets used in check 1 and about 1,135 in check 2.

- [ ] **Step 3: If check 1 misses**, treat it as a bug in a signal. For the first five sets, dump each Rust signal as a PNG, run `spec_bars.py`'s `norm(...)` on the same set, and compare signal by signal (correlation should be above 0.95). Known designed differences that may need a decision before changing code: the master's Flatten broad shapes (0.3 by default) against the study's plain solve, and `maps::curvature`'s own clamp. Report which signal differs to the owner; do not move the bar.
- [ ] **Step 4: If check 2 misses** while check 1 passes, do not tune the preset. Record the result, and tell the owner the preset button is left out of plan 2, as the spec says.
- [ ] **Step 5: Record** the printed numbers under a heading "Rust engine, <date>" at the end of `skyrim_study.md`.
- [ ] **Step 6: Checkpoint.** Check `Get-Process toolbag` finds nothing, then the whole suite (`cargo test --offline --locked --no-fail-fast -- --test-threads=2`), clippy, NUL scan, and `git -C F:\ai\dds\converter status --short --untracked-files=no` is empty.

## What plan 2 will build on

`rough::signals::prepare` (slow, cache it on the worker), `rough::mix::mix` (fast, per slider change), `Output.masks` for Show mask, `Output.{mean, p05, p95}` for the readout, `rough::files::{out_name, settings_json, rough_png}` for Save, `rough::out_size(albedo, 4096)` for the output and `out_size(albedo, 1024)` for drafts.
