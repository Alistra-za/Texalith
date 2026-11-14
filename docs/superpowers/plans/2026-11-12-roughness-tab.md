# Roughness Tab Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A fourth tab, **Roughness**, that makes a roughness map from an albedo, an optional normal and a list of masked layers, shows it lit in 3D with the albedo bound, and saves it with its recipe.

**Architecture:** Plan 1 left a library: `prepare` (slow, once per source and size) and `mix` (fast, once per slider move). This plan adds a worker thread that caches the `Prepared` and each layer's mask, a tab built to the pattern of the RNM tab, the tab's own 2D view with a colour pick, and the wiring in `app.rs`. The layer-list widgets move out of `src\rnm\tab.rs` into a shared module first, so both tabs use one copy.

**Tech Stack:** Rust, edition 2021, eframe/egui 0.36.2, egui_kittest 0.36.2, rayon, the pinned Tessalith `engine` and `render3d`. No new crate.

**Spec:** `docs\superpowers\specs\2026-11-12-roughness-layers-design.md`. This is plan 2 of 2. Plan 1 is `2026-11-12-roughness-core.md`, committed as 31fb3af. Where that plan's text and the code differ, the code is right; the signatures below were read from the code.

## Global Constraints

- Tessalith stays pinned at rev 10877c467f0d515dd8c89439f2671310a9827d32. No change to `render3d`. No new crate.
- Never edit `F:\ai\dds`. `git -C F:\ai\dds\converter status --short --untracked-files=no` must stay empty.
- No GPU test (the whole suite, `tests\bundle.rs`, `tests\frame_diff.rs`) and no Texalith launch while `toolbag.exe` runs. Check with `Get-Process toolbag` first. The per-task commands below name single test targets and need no GPU.
- No commit steps. The owner commits when asked. BASE for every task is the commit the plan starts from. No attribution lines, no version bump, no tag.
- `B:\testdata` is never copied into the repo. `research_notes\` and `reports\` stay git-ignored. Never stage `Untitled-1.png`. Never write in `dist\`.
- NUL-scan every changed file before calling the work done.
- No computer use. Check 6 is a list the owner works through.
- Python helpers go in a file and run with `py -3.13 -I <path>`.
- Output ceiling 4096 on the longest side (`from_normal::MAX_SIZE`). Files up to 8192 on a side are read (`marker::MAX_SIDE`).
- Plan 3 ports Texalith to Tessalith v3 next. Keep `engine` use to `engine::load::{image_size, load_image}`, `engine::image::Rgba32F` and `engine::ops`, and reach `render3d` only through `preview_maps` and `preview::Cmd`, as the other tabs do.
- Text on screen and in the docs: plain words, no dashes as punctuation, the Guide's voice.

## Decisions taken in this plan

These are the plan's own calls. The owner has not ruled on them.

**Code shape**

- The layer-list widgets are lifted into `src\layers.rs`, not copied. `tests\rnm_tab.rs` must pass unchanged.
- `mix` is split so the worker can keep masks between jobs. `mix(p, planes, s)` keeps its signature, so `tests\rough_holdout.rs` is not touched. `mix::Output` loses `masks`; a whole-texture layer has no mask plane at all.
- A job's layer carries its own mask image, which ends the pairing by index that the reviewer of plan 1 flagged.
- The tab has its own 2D view (`src\rough\view.rs`), as the Cubemap tab does. `MapKind` gets no new variant: it is the marker's vocabulary.

**Behaviour the design leaves open**

- The switch for tiling is a combo named **Tiling** (**Repeats**, **Does not repeat**), not **Edges** as on the Material tab, because **Edges** is one of the five amounts here.
- A **Normal's green** combo (**Guess**, **DirectX**, **OpenGL**) sits under the normal, with the Material tab's readout ("Green: DirectX (guessed)").
- Opening an albedo loads the `<base>_n` file beside it as the normal, if there is one.
- A new albedo resets the layers, the whole-map settings, **Tiling** and the green.
- A layer's mask kind is chosen when the layer is added and does not change. **Add layer** offers **By colour** and **By mask image…**. An added layer is never whole-texture: it would hide everything below it. **By colour** starts a pick at once. A new layer goes on top and starts with the bottom layer's **Base**, so adding it changes nothing until a slider moves.
- A colour layer starts at Tolerance 10 and Softness 10. A pick from the 2D view is the mean colour of a square of `max(1, width / 340)` texels round the click, because the mask is measured on a blurred albedo. After a pick the 2D view shows that layer's mask.
- With several **Metal in the preview** ticks, the preview's metal is the largest of those masks at each texel.
- An amount whose signal has no range in this texture is switched off, with a line that says why. This covers a missing normal and a texture of one flat colour.
- A normal whose shape differs from the albedo's by more than 1 % gets a warning line. It is still stretched, as the design says.
- A file over 8192 on a side, and a normal named `_msn`, are refused.
- **Save** is off while the shown map is a draft.
- **Parallax scale** is hidden on this tab: there is no parallax map.

**Departures from the design's text**

- The output is `<base>_roughness.png`, where `<base>` is the albedo's name without a trailing `_d`, `_diffuse`, `_albedo`, `_basecolor` or `_color`. The design says `<albedo name>_roughness.png`.
- The design lists `worker.rs`, `tab.rs`; this plan adds `view.rs` and `src\layers.rs`.

**Left as it is**

- The deferred minors of plan 1 stay deferred. Three of them can now be reached by a person:
  - On a tiling albedo whose longest side is not a power of two, the three shape signals are resampled with clamped edges, so their last texels at the border may not join.
  - **Lowest** above **Highest** swaps the two without saying so.
  - A cancelled job on a 4096 normal runs on to the end of its two height blurs before it stops, so the next job waits for that.

## Review Focus

Each line has its test in the task named.

1. A second albedo opened while the first is still being prepared: the first's result never shows, and **Save** stays off until the second's full map is here. Task 4, `a_second_albedo_drops_the_first_ones_result`.
2. A file over 8192 on a side, or an `_msn` normal: refused with a line that names the file, before it is decoded. Task 4, `a_file_over_8192_is_refused`, `an_msn_normal_is_refused`.
3. A texture with no range in a signal (no normal; one flat colour): those rows are off and a line says why. Task 4, `rows_without_a_signal_are_off`.
4. A slider held on a texture above 1024: a draft shows, **Save** is off on it, and the full map follows on release. Task 4, `a_held_slider_shows_a_draft_and_save_waits_for_the_full_map`.
5. A layer removed while its mask file is still being read: the file is dropped and nothing panics. Task 5, `a_mask_for_a_removed_layer_is_dropped`.

## File Structure

| File | Task | Holds |
|---|---|---|
| `src\layers.rs` (new) | 1 | Header row, file row, drag and drop, named button and checkbox, `guarded` |
| `src\rnm\tab.rs` | 1 | Uses `layers.rs` |
| `src\rough\mix.rs` | 2 | `layer_mask`, `mix_masks`; `mix` on top of them |
| `src\rough\files.rs` | 2 | `base`, `oversize`, `refuse_normal`, `sibling_normal`, `pick_colour` |
| `src\preview_maps.rs` | 2 | `albedo_dds`, `normal_dds`, `rough_dds` |
| `src\rough\worker.rs` (new) | 3 | `Job`, `Output`, `Cache`, `compute`, `spawn` |
| `src\rough\tab.rs` (new) | 4, 5, 6 | `RoughTab`: files, layers, jobs, the column, Save |
| `tests\rough_tab.rs` (new) | 4, 5, 6 | The column with a real worker |
| `src\rough\view.rs` (new) | 6 | The 2D view and the click-to-texel maths |
| `src\app.rs`, `src\main.rs`, `tests\ui.rs` | 6 | `Mode::Roughness` and the fourth tab |
| `docs\Guide.md`, `CHANGELOG.md`, `src\lib.rs` | 7 | The docs |

---

### Task 1: Shared layer-list widgets

**Files:**
- Create: `src\layers.rs`
- Modify: `src\rnm\tab.rs`, `src\cube\tab.rs:12`, `src\lib.rs`
- Test: `tests\rnm_tab.rs` (unchanged), the three unit tests that move with their functions

**Interfaces:**
- Consumes: nothing.
- Produces, in `crate::layers`:

```rust
pub const HANDLE: &str = "☰";
pub const UP: &str = "⏶";
pub const DOWN: &str = "⏷";
pub const REMOVE: &str = "🗙";
pub const GLYPHS: [&str; 4] = [HANDLE, UP, DOWN, REMOVE];
pub fn drop_slot(centres: &[f32], y: f32) -> usize;
pub fn drop_index(from: usize, slot: usize) -> usize;
pub(crate) fn guarded<T>(path: &Path, f: impl FnOnce() -> Result<T, String>) -> Result<T, String>;
pub(crate) fn named_button(ui: &mut egui::Ui, text: &str, what: &str, on: bool) -> bool;
pub(crate) fn named_checkbox(ui: &mut egui::Ui, v: &mut bool, text: &str, what: &str);

pub(crate) enum SlotPress { Choose, Clear }
/// The file name (full path on hover) or `empty`, then "Choose…" named `choose` and, when `clear` names one, a
/// clear button that is on while there is a file.
pub(crate) fn slot_row(ui: &mut egui::Ui, file: Option<&Source>, empty: &str, choose: &str, clear: Option<&str>) -> Option<SlotPress>;

pub(crate) enum HeaderPress { Up, Down, Remove }
/// One layer's header. `n` is its place, 1 for the top; `title` is shown as "Layer {n}: {title}". With `movable`
/// false the row is the title alone: no handle, no buttons. `salt` keeps two tabs' drag ids apart.
pub(crate) fn header(ui: &mut egui::Ui, salt: &'static str, uid: u64, n: usize, title: &str, movable: bool, can_up: bool, can_down: bool) -> Option<HeaderPress>;

#[derive(Default)]
pub(crate) struct Reorder { drop_at: Option<usize> }
impl Reorder {
    /// Call once a frame after the blocks are drawn. `uids` and `blocks` are the movable layers, top first. The drop
    /// area runs from the first block's top to `end`. On a release over it: the dragged layer's index and the index
    /// it goes to. While dragging it paints the insert line.
    pub(crate) fn rows(&mut self, ui: &egui::Ui, uids: &[u64], blocks: &[egui::Rect], end: f32) -> Option<(usize, usize)>;
}
```

The accessible names stay as they are today: "Drag layer {n}", "Remove layer {n}", "Move layer {n} down", "Move layer {n} up", hover text "Drag to reorder".

- [ ] **Step 1: Run the RNM tests on today's code and keep the count**

Run: `cargo test --offline --locked --test rnm_tab 2>&1 | tail -3`
Expected: `test result: ok.` Note the number passed.

- [ ] **Step 2: Move the code**

Move `HANDLE`, `UP`, `DOWN`, `REMOVE`, `GLYPHS`, `drop_slot`, `drop_index`, `guarded`, `named_button`, `named_checkbox`, `DragLayer` and the bodies of `slot_row`, the header half of `layer_rows` (`src\rnm\tab.rs:584-606`) and `drag_rows` (`:549-572`) into `src\layers.rs` under the signatures above. Their three unit tests move with them. In `src\rnm\tab.rs` keep `pub use crate::layers::GLYPHS;` (a test imports `texalith::rnm::tab::GLYPHS`), replace `drop_at` with a `Reorder`, and call `header` with salt `"rnm-drag-layer"`, `movable: true`. `src\cube\tab.rs:12` imports `crate::layers::guarded`. Add `pub mod layers;` to `src\lib.rs`.

- [ ] **Step 3: Run the RNM tests again**

Run: `cargo test --offline --locked --test rnm_tab 2>&1 | tail -3` and `cargo test --offline --locked --lib -- layers:: rnm:: cube::tab 2>&1 | tail -3`
Expected: the same count as step 1, all passing, with no edit to `tests\rnm_tab.rs`.

---

### Task 2: Masks apart from the mix, preview maps, file helpers

**Files:**
- Modify: `src\rough\mix.rs`, `src\rough\files.rs`, `src\preview_maps.rs`
- Test: the `tests` modules of those three files

**Interfaces:**
- Consumes: `Prepared`, `Settings`, `Mask`, `mask::colour`, `mask::image` (plan 1).
- Produces:

```rust
// src\rough\mix.rs
pub struct Output { pub rough: Gray, pub mean: f32, pub p05: f32, pub p95: f32 }
/// The mask of one layer at `p.size`. `None` for `Mask::Whole`. An `Image` mask with no plane is all zeros.
pub fn layer_mask(p: &Prepared, mask: &Mask, plane: Option<&Gray>) -> Option<Vec<f32>>;
/// `masks[i]` is `layer_mask` of `s.layers[i]`. `None` when `cancel` is set; it is read before each layer and
/// before Soften.
pub fn mix_masks(p: &Prepared, masks: &[Option<&[f32]>], s: &Settings, cancel: &AtomicBool) -> Option<Output>;
/// Unchanged: `layer_mask` for every layer, then `mix_masks` with a flag that is never set.
pub fn mix(p: &Prepared, planes: &[Option<&Gray>], s: &Settings) -> Output;

// src\rough\files.rs
/// The albedo's stem without one trailing `_d`, `_diffuse`, `_albedo`, `_basecolor` or `_color` (ASCII, any case).
pub fn base(albedo: &Path) -> String;
/// Why the Roughness tab will not read `path` at `size`, if it will not: a side above `marker::MAX_SIDE`.
/// "{name} is {w}x{h}; the Roughness tab reads files up to 8192 on a side, so resize it first."
pub fn oversize(path: &Path, size: (u32, u32)) -> Option<String>;
/// "{name} is a model-space normal (_msn); the Roughness tab reads tangent-space normals only."
pub fn refuse_normal(path: &Path) -> Option<String>;
/// The file `<base>_n.<ext>` in the albedo's folder; between two extensions the earlier in `tab::EXTENSIONS` wins.
pub fn sibling_normal(albedo: &Path) -> Option<PathBuf>;
/// The mean stored colour of a square of texels round `uv` (0 to 1 across and down), each channel clamped to 0..1
/// and a non-finite one read as 0. The square's side is `side = max(1, width / 340)`; its first column is
/// `min(floor(u * width), width - 1) - side / 2` and it spans `side` columns, rows likewise; it is cut at the
/// image's edges.
pub fn pick_colour(albedo: &Rgba32F, uv: [f32; 2]) -> [f32; 3];

// src\preview_maps.rs
/// The `a` slot: stored colour as sRGB (DXGI 29), alpha 255.
pub fn albedo_dds(size: (u32, u32), px: &[[f32; 4]]) -> Vec<u8>;
/// The `n` slot: alpha 255, green as `1 - g` when `flip_green`.
pub fn normal_dds(size: (u32, u32), px: &[[f32; 4]], flip_green: bool) -> Vec<u8>;
/// The `r` slot: roughness in R, `metal` (or 0) in G, 255 in B and A.
pub fn rough_dds(rough: &Gray, metal: Option<&[f32]>) -> Vec<u8>;
```

A whole-texture layer in `mix_masks` (`None`): the weight is the texel count, a mean is the plain sum over the count, and the blend writes `value`. That gives the bytes the old code gave with a plane of ones. The means stay summed in texel order.

- [ ] **Step 1: Pin today's bytes before touching `mix`**

Add the fixture to `src\rough\testkit.rs`, where Task 3's tests reach it too, and the test to `src\rough\mix.rs`, on today's code:

```rust
// src\rough\testkit.rs
/// A Colour layer over an Image layer over the Whole one, with Soften and both limits, on `pair(256, 256)`:
/// the two source images, the Image layer's plane (1 on the left half) and the recipe.
pub fn three_layers() -> (Rgba32F, Rgba32F, Gray, Settings) {
    let (a, n) = pair(256, 256);
    let plane = Gray { width: 256, height: 256, px: (0..256 * 256).map(|i| if i % 256 < 128 { 1.0 } else { 0.0 }).collect() };
    let amounts = |v: f32| Amounts { brightness: v, fine_detail: v, height: v, edges: v, crevices: v };
    let colour = Layer { mask: Mask::Colour { rgb: [0.5, 0.5, 0.5], tolerance: 20.0, softness: 15.0 }, base: 0.3, amounts: amounts(0.4) };
    let image = Layer { mask: Mask::Image { invert: true, metal: false }, base: 0.8, amounts: Amounts { brightness: -0.6, ..Amounts::default() } };
    let bottom = Layer { mask: Mask::Whole, base: 0.5, amounts: amounts(-0.3) };
    (a, n, plane, Settings { layers: vec![colour, image, bottom], soften: 1.0, lowest: 0.1, highest: 0.9 })
}

// src\rough\mix.rs tests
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
    assert_eq!(format!("{:x}", Sha256::digest(&bytes)), "PASTE");
    assert_eq!([o.mean, o.p05, o.p95].map(f32::to_bits), [0, 0, 0]); // PASTE the three values printed by the first run
}
```

Run it once so it fails and prints the real hash and the three bit patterns, paste them in, and add one line that asserts the colour mask of this recipe is soft (`o.masks[0]` holds a value strictly between 0 and 1).

Run: `cargo test --offline --locked --lib -- rough::mix::tests::a_three_layer_recipe_keeps_its_bytes`
Expected: PASS on today's code, with the pasted values.

- [ ] **Step 2: Write the failing tests for the new functions**

```rust
#[test]
fn a_whole_layer_has_no_mask_plane() {
    assert_eq!(layer_mask(&prep_pair(64), &Mask::Whole, None), None);
}

#[test]
fn an_image_mask_is_its_plane_and_zeros_without_one() {
    let p = prep_pair(64);
    let plane = Gray { width: 64, height: 64, px: (0..64 * 64).map(|i| (i % 64) as f32 / 63.0).collect() };
    let m = Mask::Image { invert: false, metal: false };
    assert_eq!(layer_mask(&p, &m, Some(&plane)), Some(plane.px.clone()));
    assert_eq!(layer_mask(&p, &m, None), Some(vec![0.0; 64 * 64]));
}

#[test]
fn mix_masks_gives_what_mix_gives() {
    let (p, plane, s) = three_layers();
    let planes = [None, Some(&plane), None];
    let made: Vec<Option<Vec<f32>>> = s.layers.iter().zip(planes).map(|(l, pl)| layer_mask(&p, &l.mask, pl)).collect();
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
```

Run: `cargo test --offline --locked --lib -- rough::mix` — Expected: FAIL to compile, `layer_mask` and `mix_masks` not found.

- [ ] **Step 3: Split `mix` into `layer_mask` and `mix_masks`, and move the seven `.masks` assertions**

None is deleted. Each moves to `layer_mask`:

| Today | Becomes |
|---|---|
| `mix.rs:138` `o.masks == vec![vec![1.0; 64 * 64]]` | `layer_mask(&p, &Mask::Whole, None) == None` |
| `mix.rs:176-178` two masks, the first is the plane, the second all ones | `layer_mask` of the Image layer `== Some(plane.px)`, of the Whole layer `== None` |
| `mix.rs:205`, `mix.rs:217` an Image layer without a file is all zeros | `layer_mask(&p, &image, None) == Some(vec![0.0; n])` |
| `files.rs:189` the colour mask is soft | `layer_mask(&p, &s.layers[0].mask, None)` holds a value strictly between 0 and 1 |
| The soft-mask line added in step 1 | The same, through `layer_mask` |

Run: `cargo test --offline --locked --lib -- rough::` — Expected: PASS, with `a_three_layer_recipe_keeps_its_bytes` unchanged and green.

- [ ] **Step 4: Pin the directions the help texts state**

The column and the Guide say that right makes raised parts and raised edges rougher. Plan 1 left the sign of Height unpinned in the fast suite. Add to `src\rough\signals.rs` tests:

```rust
#[test]
fn a_bump_is_high_and_its_top_is_an_edge() {
    use crate::from_normal::master::tests::bump_normal;
    // One raised bump in the middle of a 256 tile, DirectX green.
    let p = prepare(&flat(256, 256, [0.5, 0.5, 0.5]), Some(&bump_normal(256)), (256, 256), Edges::Repeats, Some(Green::Directx), &no()).unwrap();
    let (top, corner) = (128 * 256 + 128, 0);
    assert!(p.signals[2][top] > 0.5 && p.signals[2][corner] < 0.0, "height {} {}", p.signals[2][top], p.signals[2][corner]);
    assert!(p.signals[3][top] > 0.0, "edges {}", p.signals[3][top]);
    assert_eq!(p.signals[4][top], p.signals[4].iter().copied().fold(f32::INFINITY, f32::min), "the top is no crevice");
}
```

Run: `cargo test --offline --locked --lib -- rough::signals::tests::a_bump_is_high_and_its_top_is_an_edge`
Expected: PASS on today's code. If an assertion fails, the code's direction is the fact: stop, ledger a ruling, and correct `HELP_HEIGHT`, `HELP_EDGES`, `HELP_CREVICES` and the Guide's table in Tasks 4 and 7 to say what the code does.

- [ ] **Step 5: File helpers, tests first**

```rust
#[test]
fn the_base_drops_one_colour_suffix() {
    let b = |n: &str| base(Path::new(n));
    assert_eq!([b("C:/t/rock.png"), b("C:/t/Rock_d.dds"), b("C:/t/rock_Diffuse.png"), b("C:/t/rock_albedo.tga")], ["rock", "Rock", "rock", "rock"]);
    assert_eq!([b("C:/t/rock_basecolor.png"), b("C:/t/rock_color.png"), b("C:/t/_d.png"), b("C:/t/rock_n.png")], ["rock", "rock", "_d", "rock_n"]);
    assert_eq!(out_name(&b("C:/t/rock_d.png")), "rock_roughness.png");
}

#[test]
fn a_side_over_8192_is_refused_and_8192_is_read() {
    let p = Path::new("C:/t/big.png");
    assert_eq!(oversize(p, (8192, 8192)), None);
    assert_eq!(oversize(p, (8193, 4)).unwrap(), "big.png is 8193x4; the Roughness tab reads files up to 8192 on a side, so resize it first.");
}

#[test]
fn an_msn_name_is_refused_as_a_normal() {
    assert!(refuse_normal(Path::new("C:/t/body_MSN.dds")).unwrap().starts_with("body_MSN.dds is a model-space normal (_msn)"));
    assert_eq!(refuse_normal(Path::new("C:/t/body_n.dds")), None);
}

#[test]
fn the_normal_beside_the_albedo_is_found() {
    // A temp folder holding rock_d.png, rock_n.tga and rock_n.png: the .png wins, it is earlier in EXTENSIONS.
    // rock2_n.png is not rock's. A folder with no _n file gives None.
}

#[test]
fn a_pick_is_the_mean_of_its_square() {
    // 680 wide, 4 high: the square is 2 texels wide. Columns 339 and 340 are red and blue, the rest green.
    // pick_colour at [340.0 / 680.0, 0.5] is the mean of red and blue; at [0.0, 0.5] and at [1.0, 0.5] it is green
    // (the square is cut at the edge).
    // A texel of [f32::NAN, 2.0, -1.0, 1.0] alone in a 4 x 4 image picks [0.0, 1.0, 0.0].
}
```

Write the two commented tests in full, run to see them fail, implement, run: `cargo test --offline --locked --lib -- rough::files` — Expected: PASS.

- [ ] **Step 6: Preview maps, tests first**

```rust
#[test]
fn the_roughness_tabs_maps_pack_as_the_shader_reads_them() {
    let g = Gray { width: 2, height: 1, px: vec![0.2, 1.0] };
    let r = rough_dds(&g, Some(&[1.0, 0.0]));
    assert_eq!((&r[148..152], &r[152..156]), (&[51, 255, 255, 255][..], &[255, 0, 255, 255][..]));
    assert_eq!(&rough_dds(&g, None)[148..152], &[51, 0, 255, 255]);
    let a = albedo_dds((1, 1), &[[0.5, 2.0, f32::NAN, 0.1]]);
    assert_eq!((u(&a, 128), &a[148..152]), (29, &[128, 255, 0, 255][..])); // sRGB; alpha is always 255
    let n = normal_dds((1, 1), &[[0.5, 0.25, 1.0, 0.0]], true);
    assert_eq!((u(&n, 128), &n[148..152]), (28, &[128, 191, 255, 255][..]));
    assert_eq!(&normal_dds((1, 1), &[[0.5, 0.25, 1.0, 0.0]], false)[148..152], &[128, 64, 255, 255]);
}
```

Run: `cargo test --offline --locked --lib -- preview_maps` — Expected: FAIL, then PASS after the three functions exist. `byte` already clamps; a NaN must come out 0.

---

### Task 3: The worker

**Files:**
- Create: `src\rough\worker.rs`
- Modify: `src\rough\mod.rs` (`pub mod worker;`)
- Test: `src\rough\worker.rs` tests

**Interfaces:**
- Consumes: `prepare`, `Prepared`, `layer_mask`, `mix_masks`, `out_size`, `albedo_dds`, `normal_dds`, `rough_dds`, `resample`, `from_normal::MAX_SIZE`.
- Produces:

```rust
/// The longest side a draft is made at, while a slider is held.
pub const DRAFT_SIZE: u32 = 1024;

pub struct JobLayer {
    /// The tab's id for the layer; the mask cache is keyed by it.
    pub uid: u64,
    pub set: Layer,
    /// The mask image of a `Mask::Image` layer, as `rnm::blend::red` reads it.
    pub plane: Option<Arc<Gray>>,
}

pub struct Job {
    pub id: u64,
    pub albedo: Arc<Rgba32F>,
    pub normal: Option<Arc<Rgba32F>>,
    pub edges: Edges,
    pub green: Option<Green>,
    /// Top first; the last is the whole-texture bottom layer.
    pub layers: Vec<JobLayer>,
    pub soften: f32,
    pub lowest: f32,
    pub highest: f32,
    pub draft: bool,
    /// Set by the tab when a newer job replaces this one.
    pub cancel: Arc<AtomicBool>,
}

pub struct Output {
    pub id: u64,
    pub draft: bool,
    /// What the map was mixed from. Save reads its size, edges and green from here.
    pub prepared: Arc<Prepared>,
    /// The recipe that was mixed. Save records this, not the column's state.
    pub settings: Settings,
    /// A signal with no range in this texture, in signal order: its amount does nothing.
    pub flat: [bool; 5],
    pub rough: Gray,
    pub mean: f32,
    pub p05: f32,
    pub p95: f32,
    /// Each layer's uid and mask, in layer order; `None` for a whole-texture layer.
    pub masks: Vec<(u64, Option<Arc<Vec<f32>>>)>,
    /// The 3D preview's maps, packed on this thread; `None` from `compute` alone.
    pub preview: Option<Arc<Maps>>,
}

pub enum Reply { Done(Box<Output>), Failed { id: u64, message: String } }

impl Job {
    /// The recipe this job mixes: its layers' settings and the three whole-map values.
    pub fn settings(&self) -> Settings;
}

#[derive(Default)]
pub struct Cache { pub prepares: u32, pub mask_builds: u32, /* private: one kept set for full size, one for drafts */ }

/// `Ok(None)` when the job was cancelled.
pub fn compute(cache: &mut Cache, job: &Job) -> Result<Option<Output>, String>;
/// `compute`, then the preview's maps packed.
pub fn finish(cache: &mut Cache, job: &Job) -> Result<Option<Output>, String>;
/// The thread: before each job it drops every older queued job; a cancelled job sends nothing.
pub fn spawn(repaint: impl Fn() + Send + 'static) -> (Sender<Job>, Receiver<Reply>);
```

Rules `compute` and `finish` follow:

1. The size is `out_size((albedo.width, albedo.height), DRAFT_SIZE)` for a draft and `out_size(.., MAX_SIZE)` otherwise. When both give the same size the draft uses the full-size set, so a small texture is never prepared twice.
2. A kept `Prepared` is used again when the albedo and the normal are the same `Arc`s (`Arc::ptr_eq`) and the size, edges and green are equal. Otherwise `prepare` runs and `prepares` goes up by one.
3. A kept mask is used again when its uid, its `Mask` and its plane (`Arc::ptr_eq`) are the same and the `Prepared` is the one it was made on. Otherwise `layer_mask` runs and `mask_builds` goes up by one. Masks of uids that are not in the job are dropped.
4. `flat[k]` is true when every value of signal `k` is 0. It is found once per `Prepared`.
5. `prepare` returning `Err` while `job.cancel` is set is a cancel, not an error.
6. `a` (the albedo at the output size) and `n` (the normal at the output size, green flipped when `prepared.report` says OpenGL) are packed once per `Prepared`. Without a normal there is no `n` key. `r` is packed per job. Metal is the per-texel maximum of the masks of layers with `Mask::Image { metal: true, .. }`, or absent when none is ticked.
7. `spawn` is the loop of `from_normal::worker::spawn` (`src\from_normal\worker.rs:224-253`) with this `Cache`.

- [ ] **Step 1: Write the failing tests**

`job(albedo, normal, layers)` is a helper building a full-size `Job` with id 1, `Edges::Repeats`, green `None`, Soften 0, limits 0 and 1 and a fresh cancel flag. `bottom(base)` is `JobLayer { uid: 1, set: Layer { mask: Mask::Whole, base, amounts: Amounts::default() }, plane: None }`. Fixtures come from `rough::testkit` (`pair`, `flat`).

```rust
#[test]
fn a_new_source_gives_a_flat_map_at_its_base() {
    let (a, n) = pair(64, 64);
    let o = compute(&mut Cache::default(), &job(a, Some(n), vec![bottom(0.6)])).unwrap().unwrap();
    assert_eq!(((o.rough.width, o.rough.height), o.draft), ((64, 64), false));
    assert!(o.rough.px.iter().all(|&v| v == 0.6));
    assert_eq!((o.mean, o.p05, o.p95), (0.6, 0.6, 0.6));
    assert_eq!(o.masks.len(), 1);
    assert!(o.masks[0].1.is_none());
}

#[test]
fn a_slider_move_prepares_nothing_and_remakes_no_mask() {
    // Three jobs on the same Arcs with a Colour layer (uid 2) over the bottom: Base 0.3, then 0.4, then Tolerance changed.
    // After each: cache.prepares == 1; cache.mask_builds == 1, 1, 2.
}

#[test]
fn the_full_output_is_what_mix_gives() {
    // testkit::three_layers(): compute's rough.px equals mix(&prepare(..), &planes, &settings).rough.px for the
    // same images, edges and green, and o.settings equals those settings.
}

#[test]
fn a_draft_is_made_at_1024_and_a_small_source_is_prepared_once() {
    // A flat 2048 x 8 albedo, no normal: draft -> (1024, 4), full -> (2048, 8), cache.prepares == 2.
    // A 64 x 64 albedo: draft then full -> both (64, 64), cache.prepares == 1.
}

#[test]
fn signals_without_a_range_are_named() {
    // pair(256, 256) with its normal: flat == [false; 5]. With no normal: [false, false, true, true, true].
    // A flat albedo with no normal: [true; 5].
}

#[test]
fn a_cancelled_job_gives_nothing() {
    // The cancel flag set before compute: Ok(None), and nothing is kept (a second compute with a clear flag prepares).
}

#[test]
fn the_preview_binds_albedo_normal_and_roughness() {
    // finish on pair(64, 64) with the normal: keys a, n, r. Without it: keys a, r.
    // r's first texel is [153, 0, 255, 255] at Base 0.6.
    // An Image layer (uid 2, plane of ones, metal: true) over the bottom: r's G is 255.
    // Green given as Some(Green::Opengl): n's green byte is 255 minus the DirectX run's.
}

#[test]
fn the_newest_job_wins() {
    // The gate pattern of rnm::worker::tests::the_newest_job_wins: jobs 2 and 3 queued behind 1, only 1 and 3 answer.
}
```

Write the commented tests in full. Run: `cargo test --offline --locked --lib -- rough::worker` — Expected: FAIL to compile, no `worker` module.

- [ ] **Step 2: Implement `worker.rs` to the rules above**

Run: `cargo test --offline --locked --lib -- rough::` — Expected: PASS.

- [ ] **Step 3: Time it at 4096 in a release build**

Add an ignored test `timings_at_4096` that prints, for `pair(4096, 4096)` with its normal: the first full job, a second full job that changes Base only (one Colour layer, Soften 0, then Soften 4), `finish`'s packing alone, and a draft job with the draft set already kept.

Run: `cargo test --offline --locked --release --lib -- rough::worker::tests::timings_at_4096 --ignored --nocapture`
Expected: five times printed. Write them in the ledger. A draft job over 0.1 s, or a full Base-only job over 2 s at Soften 0, is a finding: ledger a ruling on what to cache or cut before Task 4. Until this run every time held for this code is a dev-build figure or an estimate.

---

### Task 4: The tab with one layer: files, the column, Save

**Files:**
- Create: `src\rough\tab.rs`, `tests\rough_tab.rs`
- Modify: `src\rough\mod.rs` (`pub mod tab;`), `src\tab.rs` (`HELP_GREEN_IN`, `SEAM_HINT` become `pub(crate)`)

**Interfaces:**
- Consumes: Task 1 (`layers::*`), Task 2 (`files::*`), Task 3 (`worker::*`), `rnm::files::Plane`, `rnm::blend::red`, `save::*`, `settle::*`, `export::{file_name, free_name, Planned}`, `tab::{Row, slider_row_named, hint, line, faint, warn, error_line, folder_row, EXTENSIONS}`.
- Produces:

```rust
pub const OPEN_ALBEDO: &str = "Open albedo…";

/// Where a file being read goes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Place { Albedo, Normal, Mask(u64) }

pub struct LayerState {
    /// Never reused.
    pub uid: u64,
    pub set: Layer,
    /// The mask image of a `Mask::Image` layer.
    pub plane: Option<Plane>,
}

pub struct RoughTab {
    pub albedo: Option<(Source, Arc<Rgba32F>)>,
    pub normal: Option<(Source, Arc<Rgba32F>)>,
    pub edges: Edges,
    pub green: Option<Green>,
    /// Top first; the last is the whole-texture layer and is always there once an albedo is open.
    pub layers: Vec<LayerState>,
    pub soften: f32,
    pub lowest: f32,
    pub highest: f32,
    pub outputs: Option<Arc<Output>>,
    pub folder: Option<PathBuf>,
    pub status: Option<Result<String, String>>,
    pub jobs_sent: u64,
    pub review: Option<Review>,
    pub saving: Option<Saving>,
    pub elsewhere: Vec<PathBuf>,
    // private: jobs, replies, loads, sent, settle, cancel, running, last_draft, dragging, next_uid
}

impl RoughTab {
    pub fn new(jobs: Sender<Job>, replies: Receiver<Reply>) -> RoughTab;
    /// Reads `path` on a thread. On arrival the layers and settings are reset and the `_n` file beside it is read.
    pub fn open_albedo(&mut self, path: PathBuf, ctx: &egui::Context);
    /// Reads `path` into `Place::Normal` or `Place::Mask(uid)` on a thread; the last file chosen for a place wins.
    pub fn fill(&mut self, place: Place, path: PathBuf, ctx: &egui::Context);
    pub fn clear_normal(&mut self);
    /// A file is still being read.
    pub fn busy(&self) -> bool;
    /// A job runs whose output is not here yet.
    pub fn running(&self) -> bool;
    pub fn submit(&mut self, draft: bool);
    /// Takes every reply queued; only the newest job's counts. True when a new output arrived.
    pub fn drain(&mut self) -> bool;
    pub fn draw_column(&mut self, ui: &mut egui::Ui);
    pub fn open_files(&self) -> Vec<PathBuf>;
}
```

How it behaves:

- **Loads** follow `RnmTab` (`start_load`, `poll_loads`, `guarded`): the header gives the size, `files::oversize` refuses before the file is hashed, `refuse_normal` refuses a normal before anything is read. A mask is `Plane { source, img: Arc::new(red(&img)) }`.
- **A new albedo** sets one default layer (`rough::Settings::default()`), Soften 0, limits 0 and 1, `Edges::Repeats`, green `None`, no normal, the albedo's folder as the save folder, and drops the outputs. With a file from `files::sibling_normal` it fills `Place::Normal` and sends no job yet: the normal's arrival, or its failure, sends the first one, so a set with a normal is prepared once. With no such file it calls `submit(false)` at once.
- **Jobs** follow `Tab` on the Material tab, not `RnmTab`: a job has a cancel flag, `submit` sets the old one, and `drain` takes only `id == jobs_sent`. The end of `draw_column` is the three branches of `src\tab.rs:434-454`, with every slider's `Moved::dragging` feeding `self.dragging`. The change key is the layers' `(uid, Layer)` list, the three whole-map values, `edges` and `green`. A file that arrives or is cleared calls `submit(false)` itself.
- **A drop** on the window while this tab is drawn opens the file as the albedo, as `src\tab.rs:401-404` does.
- **Save** is on when `outputs` is the newest job's (`id == jobs_sent`), is not a draft, no file is being read, no save is running and a folder is set. The name is `free_name(folder, &files::out_name(&files::base(albedo)), taken)`. It encodes on the save thread: `rough_png(&out.rough, &albedo_source, settings_json(&out.settings, &out.prepared, normal_source, &plane_sources))`, kind `MapKind::Roughness`, with `save::says_one`. `plane_sources[i]` is the mask file of the layer whose uid is `out.masks[i].0`, looked up by uid and not by the column's order.

The column, top to bottom. Every slider is a `Row` with 2 decimals unless said.

| Row | Detail |
|---|---|
| Heading "Roughness" | |
| Button `OPEN_ALBEDO`, spinner "Opening…" while `busy()` | With no albedo: `line(EMPTY)` and the status error under it, as `RnmTab::base_rows` |
| The albedo's name, strong | Then `line`: "{w} × {h}", or "{w} × {h}, made at {ow} × {oh}" when `out_size` halves it |
| Spinner and `WORKING` | While `running()` and no output of this albedo is here yet: a 4096 open takes seconds |
| "Normal" + `slot_row` | Empty text "No normal", choose "Choose normal", clear "Clear normal" |
| Green readout | From `outputs.prepared.report`, the three wordings of `src\tab.rs:517-521` |
| Combo "Normal's green" + hint | Guess, DirectX, OpenGL. Shown with a normal. Help: `tab::HELP_GREEN_IN` |
| Warning | With a normal whose `width / height` differs from the albedo's by more than 1 %: `warn(STRETCHED)` |
| Combo "Tiling" + hint | Repeats, Does not repeat. Help: `HELP_TILING`. `warn(tab::SEAM_HINT)` when the report's `seam_hint` is set |
| "Layers", strong, + hint `HELP_ORDER` | |
| One block per layer | Task 4 draws the bottom layer only: header title "Whole texture", `movable: false` |
| "Whole map", strong | |
| Soften | Name "Soften (texels at 1K)", 0 to 8, default 0, 1 decimal |
| Lowest, Highest | 0 to 1, defaults 0 and 1 |
| Readout | `line`: "Mean {mean:.2}. 90 % of the map is between {p05:.2} and {p95:.2}." |
| Bottom panel `"rough-save"` | `folder_row`, **Save** with hover "Saves as {name}", `save::status_row` |

A layer block, after its header: **Base** (0 to 1, default 0.6), the button `PRESET`, then **Brightness**, **Fine detail**, **Height**, **Edges**, **Crevices** (each -1 to 1, default 0). The sliders are named "Layer {n} base", "Layer {n} brightness", "Layer {n} fine detail", "Layer {n} height", "Layer {n} edges", "Layer {n} crevices". An amount whose `outputs.flat[k]` is true is drawn inside `ui.add_enabled_ui(false, ..)`. Under the amounts: `faint(NEEDS_NORMAL)` when there is no normal, and `faint(&format!("{NO_RANGE} {names}."))` naming any other flat signal, joined with ", ". The scroll area's id salt is `"rough-column"`.

Exact text:

```rust
const EMPTY: &str = "Open an albedo (the colour map) to make a roughness map from it.";
const WORKING: &str = "Making the roughness map…";
const STRETCHED: &str = "The normal has another shape than the albedo, so it is stretched to fit.";
const NEEDS_NORMAL: &str = "Height, Edges and Crevices need a normal map.";
const NO_RANGE: &str = "This texture has no range in";
pub const PRESET: &str = "Dark and recessed is rougher";
const HELP_ORDER: &str = "A layer covers the ones below it where its mask is white. The bottom layer covers the whole texture.";
const HELP_TILING: &str = "Says whether opposite edges join up; leave it on Repeats for tiling textures, and choose Does not repeat only for a crop or single photo.";
const HELP_BASE: &str = "Sets the roughness of this layer's area, from 0 for mirror smooth to 1 for fully matte; set it first, in the 3D view, because the level matters more than any detail.";
const HELP_PRESET: &str = "A mild start measured on game textures, where it beat a flat map on two sets in three: dark parts and crevices get rougher, edges smoother. Base is left as it is.";
const HELP_BRIGHTNESS: &str = "Right makes the bright parts of the albedo rougher, left makes them smoother; which way is right depends on the material, so try both.";
const HELP_FINE: &str = "Uses the albedo's fine grain without its broad light and dark areas; right makes bright specks rougher, left makes them smoother.";
const HELP_HEIGHT: &str = "Uses the height solved from the normal; right makes raised parts rougher, left makes them smoother.";
const HELP_EDGES: &str = "Uses the normal's edges; right makes raised edges rougher and creases smoother, left makes edges smoother, as wear does.";
const HELP_CREVICES: &str = "Uses the narrow dips in the height; right makes crevices rougher, as dirt does, and left makes them smoother.";
const HELP_SOFTEN: &str = "Blurs the finished map; raise it if the roughness looks noisier than the surface, and leave it at 0 to keep every detail.";
const HELP_LOWEST: &str = "Nothing in the map goes below this. Community Shaders reads anything under 0.04 as 0.04.";
const HELP_HIGHEST: &str = "Nothing in the map goes above this.";
```

- [ ] **Step 1: Write the failing tests in `tests\rough_tab.rs`**

The rig is `tests\rnm_tab.rs`'s (`rig`, `rig_dt`, `temp`, `png`, `settle`, `press`) with `RoughTab` and `rough::worker::spawn`. `rig_fake()` is the same column over plain channels with no worker, as `tests\tab.rs:115` does it: the test reads the jobs sent and delivers outputs by hand. `settle` waits until nothing loads and `outputs` is the newest job's and not a draft. `png_sized(dir, name, w, h, f)` writes other sizes. A slider is set through the state (`h.state_mut().layers[0].set.base = 0.3`), then `settle`.

| Test | Asserts |
|---|---|
| `the_empty_tab_says_what_to_open` | `EMPTY` is on screen; no **Save** button |
| `an_albedo_gives_a_flat_map_at_0_6` | every texel of `outputs.rough` is 0.6; "Mean 0.60. 90 % of the map is between 0.60 and 0.60." is on screen; one layer, titled "Layer 1: Whole texture" |
| `the_normal_beside_the_albedo_is_read` | `rock.png` and `rock_n.png` in one folder: `normal` is `rock_n.png`; "Green: DirectX (guessed)" or its undetermined wording is on screen |
| `rows_without_a_signal_are_off` | No normal: sliders "Layer 1 height", "Layer 1 edges", "Layer 1 crevices" are disabled and `NEEDS_NORMAL` shows. A one-colour albedo: "This texture has no range in Brightness, Fine detail." shows and both sliders are disabled |
| `base_and_the_amounts_move_the_map` | Base 0.3: `outputs.mean` is 0.3 within 1e-4. Brightness 1.0 on a gradient albedo: the variance of `outputs.rough.px` is above 1e-4 and the mean still 0.3 within 1e-3 |
| `the_preset_sets_the_fitted_amounts` | Pressing `PRESET` leaves Base and sets the amounts to `DARK_RECESSED` |
| `a_held_slider_shows_a_draft_and_save_waits_for_the_full_map` | `rig_fake()`, after the pattern of `tests\tab.rs:115`: while "Layer 1 base" is dragged and held past the rest, a job with `draft == true` is sent; after release the last job has `draft == false`. A draft `Output` delivered for the newest id is shown and leaves **Save** disabled; a full one enables it |
| `save_writes_the_marked_png` | `rock_d.png` saves `rock_roughness.png`; `marker::read` gives kind `Roughness`, the albedo as source, `settings["layers"][0]["base"] == 0.6`, `settings["edges"] == "repeats"`; the 16-bit value of texel 0 is 39321 |
| `a_file_over_8192_is_refused` | An 8193 x 1 PNG as the albedo: the status names it with `oversize`'s sentence and no albedo is set |
| `an_msn_normal_is_refused` | `fill(Place::Normal, "x_msn.png")`: the status has `refuse_normal`'s sentence, `normal` stays `None`, and the map already shown stays |
| `a_normal_of_another_shape_says_it_is_stretched` | A 16 x 16 albedo and a 32 x 16 normal: `STRETCHED` shows. A 32 x 32 normal: it does not |
| `a_second_albedo_drops_the_first_ones_result` | `open_albedo(a)` then `open_albedo(b)` before the first settles: after `settle` the albedo is `b`, `outputs.prepared.size` is `b`'s, and no frame showed an output for `a` with `b` set. Right after `b` is accepted `outputs` is `None` and **Save** is disabled |
| `a_new_albedo_resets_the_recipe` | Base 0.2, Soften 3 and Does not repeat, then another albedo: Base 0.6, Soften 0, Repeats |
| `an_open_with_a_normal_beside_it_sends_one_job` | `rig_fake()`: `rock.png` with `rock_n.png` beside it sends exactly one job, and it carries the normal. An albedo alone sends one job at once. A `rock_n.png` that cannot be decoded: the status names it and one job without a normal is sent |
| `the_column_says_it_is_working_until_the_first_map` | `rig_fake()`: after the albedo is accepted `WORKING` is on screen; after an output for the newest id is delivered it is gone |

Run: `cargo test --offline --locked --test rough_tab` — Expected: FAIL to compile, no `rough::tab`.

- [ ] **Step 2: Implement `tab.rs`**

Run: `cargo test --offline --locked --test rough_tab` — Expected: PASS, 15 tests.

- [ ] **Step 3: Run the neighbours**

Run: `cargo test --offline --locked --lib -- rough:: layers::` and `cargo test --offline --locked --test rnm_tab 2>&1 | tail -3`
Expected: PASS.

---

### Task 5: The layer list: colour and image masks, add, remove, reorder

**Files:**
- Modify: `src\rough\tab.rs`, `tests\rough_tab.rs`

**Interfaces:**
- Consumes: Task 4's `RoughTab`, `layers::{header, HeaderPress, Reorder, slot_row, SlotPress, named_checkbox}`.
- Produces:

```rust
impl RoughTab {
    /// A `Mask::Colour` layer on top: mid-grey, Tolerance 10, Softness 10, the bottom layer's Base, amounts 0.
    pub fn add_colour_layer(&mut self) -> u64;
    /// A `Mask::Image { invert: false, metal: false }` layer on top with no file yet, the bottom layer's Base.
    pub fn add_image_layer(&mut self) -> u64;
    /// Takes the layer away, with a mask file still being read for it. The bottom layer stays.
    pub fn remove_layer(&mut self, uid: u64);
    /// The layer at `from` ends at `to`. The bottom layer does not move and nothing goes below it.
    pub fn move_layer(&mut self, from: usize, to: usize);
}
```

- The header title is "Colour", "Mask image" or "Whole texture". Every layer but the last is `movable`; `can_down` is `i + 2 < count`. `Reorder::rows` gets the movable layers only, and `end` is the top of the bottom layer's block.
- **Add layer** is a menu button under the bottom block: "By colour" calls `add_colour_layer`; "By mask image…" opens the file dialog and adds the layer only when a file is picked, then `fill(Place::Mask(uid), ..)`.
- A colour block, under its header: `ui.color_edit_button_srgb` on the colour as bytes (the stored colour is sRGB 0 to 1; `color_edit_button_rgb` reads linear values and must not be used). The bytes are written back only when the button's response says `changed()`, so a colour picked from the 2D view is not rounded to 8 bits on the next frame. Then **Tolerance** and **Softness** (0 to 50, default 10, 1 decimal), named "Layer {n} tolerance" and "Layer {n} softness".
- An image block: `slot_row` (empty "No mask", choose "Choose mask for layer {n}", no clear), then checkboxes "Invert" (named "Invert mask of layer {n}") and "Metal in the preview" (named "Show layer {n} as metal in the preview"), each with a hint.

```rust
const HELP_TOLERANCE: &str = "Sets how far a colour may be from the picked one and still be fully inside the mask; raise it if the mask has holes, and lower it if it spills onto other materials.";
const HELP_SOFTNESS: &str = "Sets how wide the fade at the mask's edge is; raise it if the border shows as a line, and set it to 0 for a hard edge.";
const HELP_INVERT: &str = "Uses the black parts of the mask image and not the white.";
const HELP_METAL: &str = "Lights the white parts of this mask as metal in the 3D view. Preview only: no metal map is saved.";
```

- [ ] **Step 1: Write the failing tests**

`halves(dir)` is a 16 x 16 albedo, left half `[0.8, 0.2, 0.2]`, right half `[0.2, 0.2, 0.8]`. `left(dir, name)` is a mask PNG, white on the left half.

| Test | Asserts |
|---|---|
| `a_new_layer_goes_on_top_and_changes_nothing` | Base 0.3 on the bottom, then `add_colour_layer`: two layers, the new one first with Base 0.3; after `settle` every texel is still 0.3 |
| `a_colour_layer_covers_its_colour` | On `halves`: the colour layer's `rgb` set to red, Base 0.9, bottom 0.2, Softness 0: texel (2, 8) is 0.9 and texel (13, 8) is 0.2 |
| `an_image_layer_covers_the_white_of_its_mask_and_invert_swaps_it` | `add_image_layer`, `fill` with `left`, Base 0.9 over 0.2: left 0.9, right 0.2. With Invert: left 0.2, right 0.9 |
| `the_bottom_layer_has_no_remove_or_move_buttons` | With two layers: "Remove layer 1" exists, "Remove layer 2" does not; "Move layer 1 down" is disabled; `remove_layer(bottom uid)` leaves two layers; `move_layer(0, 1)` and `move_layer(1, 0)` leave the order |
| `layers_above_the_bottom_reorder` | Three layers: `move_layer(0, 1)` swaps the two upper ones and a job follows (`jobs_sent` goes up). The drag test of `tests\rnm_tab.rs`, with the release below the bottom block: the order is unchanged |
| `removing_a_layer_remakes_the_map` | The covered half goes back to the bottom's Base |
| `a_mask_for_a_removed_layer_is_dropped` | `fill(Place::Mask(uid), ..)` then `remove_layer(uid)` in the same frame: after `settle` there is one layer, `busy()` is false and no status error |
| `save_records_every_layer_and_takes_a_free_name` | A colour layer over an image layer whose mask file is named `rock_roughness.png`: the save is `rock_roughness1.png`; its marker's `layers` has 3 entries, kinds "colour", "image" (with the mask's path and hash) and "whole" |
| `the_metal_tick_reaches_the_preview` | "Metal in the preview" on the image layer: the `r` map of `outputs.preview` has G 255 at a left texel and 0 at a right one |

Run: `cargo test --offline --locked --test rough_tab` — Expected: the 9 new tests FAIL to compile or fail.

- [ ] **Step 2: Implement the layer list**

Run: `cargo test --offline --locked --test rough_tab` — Expected: PASS, 24 tests.

---

### Task 6: The fourth tab in the window, the 2D view, the colour pick

**Files:**
- Create: `src\rough\view.rs`
- Modify: `src\rough\mod.rs`, `src\rough\tab.rs`, `src\app.rs`, `src\main.rs`, `tests\ui.rs`, `tests\rough_tab.rs`

**Interfaces:**
- Consumes: `RoughTab`, `Output`, `files::pick_colour`, `view2d::{gray_image, rgb_image}`.
- Produces:

```rust
// src\rough\view.rs
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show { Roughness, Albedo, Mask(u64) }

/// Where `pos` lands in an image drawn in `whole` as `n` x `n` copies: across and down, 0 to 1 within one copy.
/// `None` outside `whole`.
pub fn uv_at(whole: egui::Rect, n: usize, pos: egui::Pos2) -> Option<[f32; 2]>;

// src\rough\tab.rs
// Three new public fields on RoughTab:
//   pub show: Show            starts at Show::Roughness
//   pub repeat: bool          "Repeat 2x2"
//   pub picking: Option<u64>  the layer the next click on the 2D albedo sets the colour of
impl RoughTab {
    /// The 2D view: a "Map" combo, "Repeat 2x2", and the image fitted and centred. Applies a pick.
    pub fn draw_centre(&mut self, ui: &mut egui::Ui);
    /// True once after a press that needs the 2D view (a pick started, Show mask): the app switches to 2D.
    pub fn take_flat(&mut self) -> bool;
}

// src\app.rs
pub enum Mode { FromNormal, Rnm, Cube, Roughness }
impl App {
    pub fn new(tx: Sender<Cmd>, rx: Receiver<Reply>, shaders_label: String, tab: Tab, rnm: RnmTab, cube: CubeTab, rough: RoughTab) -> App;
}
// and a public field `rough: RoughTab` on App
```

The 2D view:

- The combo lists "Roughness", "Albedo" and "Mask of layer {n}" for each layer that has a mask. A `Show::Mask` whose layer is gone falls back to `Show::Roughness`.
- Textures are the tab's own and are not in `App::textures`, which is cleared on every output. The albedo's texture (`view2d::rgb_image`) is made once per albedo. The roughness texture is keyed by the output's id, a mask's by `(uid, output id)`. A whole-texture mask is not listed.
- The image is `ui.allocate_rect(.., Sense::click())` per copy, laid out as `view2d::draw` lays its copies out, and named "Roughness", "Albedo" or "Mask of layer {n}" for accessibility.
- While `picking` is set the view shows the albedo whatever the combo says, with a line above it, "Click the albedo to pick the colour for layer {n}." and a "Cancel" button. A click sets that layer's `rgb` to `pick_colour(albedo, uv_at(..))`, clears `picking` and sets `show` to that layer's mask.

In the column (this task adds two buttons to Task 5's blocks):

- A colour block gets "Pick from the 2D view", named "Pick colour for layer {n} from the 2D view". It sets `picking` and asks for the 2D view.
- A colour or image block gets "Show mask", named "Show mask of layer {n}". It sets `show` and asks for the 2D view.
- "By colour" in **Add layer** also starts a pick for the new layer.

In `app.rs`:

- The tab bar gets "Roughness". If four buttons do not fit `COLUMN_MIN` (300), wrap the row with `ui.horizontal_wrapped`; `COLUMN_MIN` stays.
- `drain`, `has_outputs`, `active_maps` (`o.preview.clone()`), and the push when new outputs arrive get a `Mode::Roughness` arm.
- Each tab's `elsewhere` is the other three tabs' `open_files()`.
- After the column is drawn in `Mode::Roughness`: `if self.rough.take_flat() { self.flat = true; }`.
- The centre in 2D with outputs calls `self.rough.draw_centre(ui)`; without outputs it says "Open an albedo to see its roughness here."
- **Parallax scale** is hidden for `Mode::Roughness` as it is for `Mode::Cube`.
- `main.rs` spawns `rough::worker::spawn` with its own repaint clone and passes `RoughTab::new(..)`. `tests\ui.rs`'s `rig` gets the two channels and keeps both ends alive in `Rig`.

- [ ] **Step 1: Write the failing tests**

In `src\rough\view.rs`:

```rust
#[test]
fn a_click_lands_in_its_copy() {
    let whole = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(200.0, 100.0));
    assert_eq!(uv_at(whole, 1, egui::pos2(150.0, 75.0)), Some([0.25, 0.25]));
    // Repeat 2x2: each copy is 100 x 50. A click in the right-hand, lower copy reads as that copy's own place.
    assert_eq!(uv_at(whole, 2, egui::pos2(225.0, 137.5)), Some([0.25, 0.75]));
    assert_eq!(uv_at(whole, 2, egui::pos2(99.0, 75.0)), None);
}
```

In `tests\rough_tab.rs`, with `rig_centre()`: the column in a left panel and `draw_centre` in the central panel.

| Test | Asserts |
|---|---|
| `a_pick_on_the_red_half_masks_that_half` | On `halves`: `add_colour_layer`, press "Pick colour for layer 1 from the 2D view", `take_flat()` is true once, the line "Click the albedo to pick the colour for layer 1." shows, click the image at a quarter of its width: the layer's `rgb` is `[0.8, 0.2, 0.2]` within 0.01, `picking` is `None`, `show` is that layer's mask, and after `settle` the layer's mask in `outputs.masks` is above 0.99 at texel (2, 8) and under 0.01 at (13, 8) |
| `cancel_ends_a_pick_and_keeps_the_colour` | "Cancel": `picking` is `None`, the `rgb` is unchanged |
| `the_2d_view_lists_roughness_albedo_and_each_mask` | With a colour layer: the "Map" combo's choices are "Roughness", "Albedo", "Mask of layer 1"; "Show mask of layer 1" sets `show`; removing the layer brings `show` back to `Show::Roughness` |
| `a_slider_move_does_not_make_the_albedo_texture_again` | Count `ctx.tex_manager().read().num_allocated()` (or the allocated ids) in the Albedo view before and after a Base change and `settle`: the same |

In `tests\ui.rs`:

| Test | Asserts |
|---|---|
| `the_tab_bar_switches_columns` (extend) | "Roughness" shows the heading "Roughness" and `OPEN_ALBEDO` |
| `roughness_outputs_reach_the_preview_as_a_n_r` | A delivered `Output` whose `preview` has `a`, `n`, `r`: the `SetContent` sent holds those three slots and no `p`; a second output with only `r` changed sends one `SwapMap("r", ..)` |
| `the_roughness_tab_hides_parallax_scale` | No "Parallax scale" slider in `Mode::Roughness`; it is there in `Mode::FromNormal` |
| `the_three_columns_fit_at_the_checked_widths`, `nothing_leaves_the_window_at_the_checked_widths` (extend) | "Roughness" is added to each test's tab list, with an output delivered |
| `a_file_open_in_the_roughness_tab_is_kept_by_the_other_tabs` | With an albedo set on `app.rough`, after one frame `app.rnm.elsewhere` and `app.tab.elsewhere` hold its path |

Run: `cargo test --offline --locked --test ui --test rough_tab` — Expected: FAIL to compile (`App::new` takes 6 arguments, no `Mode::Roughness`).

- [ ] **Step 2: Implement the view, the two buttons and the wiring**

Run: `cargo test --offline --locked --test ui --test rough_tab --test rnm_tab --test cube_tab --test tab` — Expected: PASS.

A draft replaces a full-size map through `Cmd::SwapMap`, which ends in `Renderer::replace_texture` with the new DDS bytes (`src\preview.rs:235-238`). The Material tab's 1024 drafts already go into 4096 slots this way, so this tab needs nothing more.

---

### Task 7: Docs, the whole suite, the owner's list

**Files:**
- Modify: `docs\Guide.md`, `CHANGELOG.md`, `src\lib.rs:1`

- [ ] **Step 1: The Guide**

In the first paragraph "three tabs" becomes "four tabs". `src\lib.rs:1` names the four tabs. Add this section after "Make a cubemap (Cubemap tab)":

```markdown
## Make a roughness map (Roughness tab)

1. Click **Open albedo…**, or drop the colour map on the window. A `<base>_n` file beside it is opened as the normal; **Choose…** under **Normal** picks another.
2. Switch the centre view to **3D** and set **Base**. This is the step that matters: a map at the wrong level looks wrong whatever its detail, and no setting can guess the level for you. The light does not move, so orbit the form to slide the highlight over the surface.
3. Add detail with the five amounts. Each one runs from -1 to 1 and starts at 0. Right makes that feature rougher, left makes it smoother.
4. For a texture with more than one material, click **Add layer** and give each material its own **Base**.
5. Pick a folder under **Save to** and click **Save**. The file is `<base>_roughness.png`.

`<base>` is the albedo's name without its `_d`, `_diffuse`, `_albedo`, `_basecolor` or `_color` suffix. The map is the albedo's size, halved until its longest side is 4096 or less.

| Amount | What it reads | Right makes rougher |
|---|---|---|
| **Brightness** | The albedo's light and dark | Bright parts |
| **Fine detail** | The albedo's grain, without its broad areas | Bright specks |
| **Height** | The height solved from the normal | Raised parts |
| **Edges** | The normal's edges and creases | Raised edges |
| **Crevices** | Narrow dips in the height | Crevices |

**Height**, **Edges** and **Crevices** need a normal map. An amount is switched off when this texture gives it nothing to read, and a line under the amounts says which.

**Dark and recessed is rougher** sets a mild start: Brightness -0.15, Edges -0.07, Crevices 0.07. It was fitted on half of 2,270 game texture sets and beat a flat map on two in three of the other half. No single direction fits every material, so treat it as a first try and turn the amounts by eye.

A layer covers the layers below it where its mask is white. The bottom layer covers the whole texture and stays.

- **By colour**: click **Pick from the 2D view**, then click the material in the albedo. **Tolerance** widens the mask to nearby colours; raise it if the mask has holes, lower it if it spills onto another material. **Softness** fades its edge.
- **By mask image…**: a grey image, white where the layer applies. **Invert** swaps it. **Metal in the preview** lights the white parts as metal in the 3D view; no metal map is saved.
- **Show mask** shows a layer's mask in the 2D view.

**Soften** blurs the finished map. **Lowest** and **Highest** clamp it. Community Shaders reads anything under 0.04 as 0.04.

While you hold a slider on a map larger than 1024, a smaller draft is shown and **Save** is off. The full map follows when you let go.
```

Check each bold name against the constants in `src\rough\tab.rs`; the code's wording wins and the Guide is corrected to match. In "Check the result" add: "The **Roughness** tab binds the albedo, the normal and the roughness; **Parallax scale** is not shown there."

- [ ] **Step 2: The changelog**

Above `## 0.1.1` add:

```markdown
## Unreleased

### Roughness tab

- A fourth tab makes a roughness map from an albedo and, if there is one, its normal. **Base** sets the level; five amounts (**Brightness**, **Fine detail**, **Height**, **Edges**, **Crevices**) add detail, each from -1 to 1.
- Layers give each material of an atlas its own **Base** and amounts. A layer's mask is a picked colour or a grey image.
- The 3D preview shows the result lit, with the albedo, the normal and the roughness bound. A mask can be shown as metal there.
- **Save** writes `<base>_roughness.png` with the whole recipe in its marker.
```

- [ ] **Step 3: The whole suite**

Run `Get-Process toolbag -ErrorAction SilentlyContinue`. Only if it prints nothing: `cargo test --offline --locked 2>&1 | tail -15` and `cargo clippy --offline --locked --all-targets -- -D warnings`.
Expected: every target `ok`, 0 failed; clippy exits 0. If `toolbag.exe` runs, run every target except `bundle` and `frame_diff` by name and say so in the final message.

- [ ] **Step 4: The hold-out, once**

`mix` changed, so run the two checks of plan 1 again:

```text
ROUGH_TESTDATA="B:/testdata/textures-10k" ROUGH_SPEC_BARS="research_notes/Roughness generation/signal_study/spec_bars.csv" cargo test --offline --locked --release --test rough_holdout -- --ignored --nocapture
```

Expected: check 1 median R2 0.407, check 2 beats flat on 0.671 of 1135, as before. About 3 minutes.

- [ ] **Step 5: Closing checks**

NUL-scan the changed files. `git -C F:\ai\dds\converter status --short --untracked-files=no` prints nothing. `git status --short` shows no file under `research_notes\`, `reports\`, `dist\`, and not `Untitled-1.png` as staged.

- [ ] **Step 6: The owner's list (check 6)**

Put this list in the final message. The executor does not open the app.

1. Open a tiling rock or wood albedo with its `_n` beside it. Does the map start flat, and does the ball look right once **Base** is set by eye?
2. Press **Dark and recessed is rougher**, then double the three amounts. Does the detail sit where dirt and wear would?
3. Open an atlas with metal and cloth. Add a **By colour** layer, pick the metal, and check **Show mask**. How far must **Tolerance** go, and are 10 and 10 good starting values?
4. Hold a slider on a 4096 albedo. Does the draft keep up, and does the full map follow on release?
5. Save, encode with Tessalith, and look in game beside the hand-made roughness of the same set.
6. With no normal: are the three switched-off rows and their line clear?

Also update the memory note `texalith-project.md`: "No From diffuse tab for now" is narrowed, an albedo is now an input for roughness only.
