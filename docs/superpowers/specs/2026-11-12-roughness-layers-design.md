# Roughness tab: design

Written 2026-11-12. Status: approved by the owner on 2026-11-12. Plan 1 (the library, `src\rough\`) is built.

Evidence is in `research_notes\Roughness generation\` (`signal_study.md`, `skyrim_study.md`, `tools_and_practice.md`, `ml_and_datasets.md`). Numbers below come from there.

## Intent

Texalith makes height, AO, curvature and cavity from a normal, but no roughness. People converting a set to PBR have an albedo and a normal and must build roughness by hand elsewhere. This tab makes a roughness map from those two files.

The measurements set the shape of the tool:

- The level matters most and cannot be guessed. A wrong level costs 0.15 to 0.18; a flat map at the right level costs 0.07 to 0.10. So the base value is the first control, and it is judged in the lit preview.
- No signal has one direction across all materials. Every amount is signed.
- Atlases need regions: 4 regions gain +0.14 over one global mix on atlas folders, and a metal mask as its own region gains +0.14 where metal sits beside non-metal.

## Decided by the owner

- A layer stack with masks, not separate maps per material and not one panel with saved variants ("Go A", 2026-11-12).
- No ML model ("Don't bother with pbrify, not worth it", 2026-11-12).

Everything else in this document is a call made while writing it. The owner has not ruled on those.

## Approaches considered

| | What | Trade-off |
|---|---|---|
| A, chosen | One stack of layers, like the RNM layer list. A layer is a mask, a base value and signed amounts | Most UI. Handles atlases in one file |
| B | A separate roughness map per material, merged in another tool | Same maths, needs a second tool to finish |
| C | One panel, variants saved under numbered names | Cheapest. Loses the atlas gain |

The numbered save names already give C's variants on top of A.

## Goals

1. A roughness map from an albedo and a normal, with a base value per region.
2. The 3D preview shows the result lit, with the albedo, the normal and the roughness bound.
3. The same settings give the same look at any output size.
4. The save carries its recipe in the marker, like every other Texalith output.

## Non-goals

- Guessing the base value, fitting settings automatically, or learning them from another set. Settings carried from one set to another came out inverted on 26 % of pairs.
- ML models.
- Making a metal map. A metal mask can be opened as a layer's mask.
- Reading gloss from a normal's alpha, and a start value from NIF shininess. Both are untested.
- Packed RMAOS output, grunge or noise layers, painting masks in the app, reopening a saved file's settings.

## Anti-goals

- A default that hides the base value or picks a direction silently. The map must start flat at a visible base value.
- A material menu of start values. Group means barely beat one global value (0.142 against 0.155).

## Constraints

- Tessalith stays pinned at 2.1. No change to `render3d`.
- No new crate.
- GPL-3. AwesomeBump and Laigter are GPL-3 and may be read. TruePBR-Manager is CC BY-NC: ideas only.
- Output ceiling 4096 on the longest side, as on the Material tab.
- `B:\testdata` must not be redistributed or committed.

## The tab

A fourth tab, "Roughness", built to the pattern of the RNM tab (`src\rnm\tab.rs`): a struct with `new`, `drain`, `draw_column`, `open_files`, its own worker thread, `settle` for held sliders, `save::start` and `save::status_row`. `Mode` in `src\app.rs` gets a fourth variant.

### Inputs

- **Albedo**, required. Brightness, colour masks and the preview need it.
- **Normal**, optional. Without it the three shape amounts are disabled and the preview uses a flat normal. Green is detected as on the Material tab.
- The output is the albedo's size, halved until the longest side is 4096 or less. The normal is resampled to match. Held sliders run a draft at 1024.

### Signals

Each signal is a grey field at the output size. Blur widths are a share of the width, so 1K and 2K give the same look.

| Amount | Signal |
|---|---|
| Brightness | Rec.709 luma of the stored albedo values |
| Fine detail | Brightness minus its blur at width/256 |
| Height | Height solved from the normal (`master::build`), minus its blur at width/32 |
| Edges | Curvature from the normal (`maps::curvature`), 0 on flat |
| Crevices | The height's blur at width/170 minus the height, kept where positive |

- Crevices uses the cheap height difference that was measured, not the Material tab's visibility march.
- Normalising, in this order: subtract the midpoint of the signal's 5th and 95th percentiles over the whole texture, divide by half that range, clamp to ±2. A signal with no range is 0.
- Inside a layer each normalised signal is then centred on its mean under that layer's mask. So Base is the mean roughness of the layer's region.
- The height is solved at the power-of-two size `master::build` needs, with `MasterOpts` defaults, then resampled to the output size.
- A sixth signal from the study, peaks, is left out on purpose. It adds 0.02 (0.42 against 0.40).

### A layer

`value = Base + 0.25 × Σ amount × signal`, amounts from -1 to +1. An amount of 1 moves the texels at the signal's 95th percentile by 0.25.

Controls in each layer block:

- **Mask**: Whole texture, Colour, or Image.
  - Colour: a picked colour, Tolerance and Softness. Distance is measured in Lab on the albedo blurred at width/680. The colour is picked by clicking the 2D view, or with the colour button.
  - Image: a grey file, red channel, with Invert. Loaded like an RNM mask. A tick, "Metal in the preview", binds it as metal in 3D.
- **Base**, 0 to 1.
- **Brightness, Fine detail, Height, Edges, Crevices**, each -1 to +1, starting at 0.
- **Preset button**: "Dark and recessed is rougher". Sets Brightness -0.15, Edges -0.07, Crevices +0.07, Fine detail 0 and Height 0, and leaves Base alone. These are the fitted values from check 2 below. They are mild on purpose: the user turns them up by eye.
- **Show mask**: the 2D view shows this layer's mask.

The list works like the RNM list: add, remove, arrows, drag and drop, top first. The bottom layer is Whole texture and cannot be removed. A layer covers what is below it by its mask: `out = below × (1 − mask) + value × mask`.

A new source starts with one layer at Base 0.6 and all amounts 0, which is a flat map.

### Whole map

- **Soften**: a blur, 0 to 8 texels at 1K.
- **Lowest and Highest**: a clamp, 0 and 1 to start. A hint says Community Shaders clamps at 0.04.
- **Readout**: mean, and the 5th to 95th percentile range of the output.

### Preview

- 2D: the roughness map, the albedo (to pick a colour from), or the selected layer's mask.
- 3D: slot `a` is the albedo as sRGB, `n` the normal, `r` is roughness in R, the ticked metal mask or 0 in G, 255 in B and A. Preview maps are packed on the worker.
- The light is fixed at the pinned `render3d`. Orbiting the camera moves the highlight and stands in for a moving light.

### Save

- `<albedo name>_roughness.png`, grey, written like the Material tab's grey maps, with a numbered name when taken (`export::free_name`).
- A new `MapKind::Roughness`. The marker records both sources with hashes, every layer (mask kind and its values or file, base, amounts) and the whole-map settings.

## New code

- `src\rough\`: `mod.rs` (settings, layer model), `signals.rs`, `mask.rs` (Lab, colour distance), `mix.rs`, `worker.rs`, `files.rs`, `tab.rs`.
- A public Gaussian blur. `maps::blur` is private today; make it reachable or move it.
- sRGB to Lab. Nothing like it exists yet.
- The layer-list code in `src\rnm\tab.rs` (uid, `Act`, drag and drop, `slot_row`) is copied or lifted into a shared module. The builder chooses.

## Validation

These checks do not rely on anyone's opinion of the output.

1. **The signals match the study.** `signal_study\spec_bars.py` runs this document's five signals and normalisation in Python on the 2,270 varying sets of `B:\testdata`: a least-squares fit of the five amounts per set reaches a median R2 of 0.40, and limiting amounts to ±1 costs nothing (5 % of sets want more). The Rust signals must reach a median within 0.05 of 0.40 on the same sets. A miss is treated as a bug: compare each signal with the Python one on five sets before changing anything else.
2. **The preset beats a flat map.** The same script fits one set of amounts on every second set, with each set's mean removed, and gets Brightness -0.15, Fine detail 0.00, Height -0.02, Edges -0.07, Crevices +0.07. On the other half, with Base at each set's true mean, that preset beats the flat map on 66 % of sets (RMSE 0.096 against 0.103) and comes out inverted on 19 %. The Rust engine with the preset's values must beat the flat map on at least 60 % of that half. If it does not, the preset button is left out. It is not tuned until it passes.
3. **Size.** The same settings at 2048, downsized, differ from the 1024 result by less than 0.02 on average.
4. **Tiling.** On a tiling source, rolling the inputs by half a tile and rolling the output back gives the same map to within 1/255.
5. **Marker.** A saved file's marker holds every setting needed to make it again, and the same inputs and settings give the same bytes.
6. **The owner's eye**, in the app and in game.

Checks 1 and 2 read `B:\testdata` and are ignored tests or a small tool that takes the folder as an argument. Their results go in `research_notes\Roughness generation\`.

## Left to the builder

- Whether the 2D view can report a clicked texel as it is, or needs a small change.
- Whether tiling comes from the Material tab's detection or from a switch.
- Draft size and delay values, widget layout, wording of hints.
- How the plan is split. Likely: signals and mix as a library with checks 1 to 4, then the tab, then the preview and save.

## Docs to change when it ships

`docs\Guide.md` gets a "Make a roughness map (Roughness tab)" section, and `CHANGELOG.md` a `### Roughness tab` entry. The recorded decision "No From diffuse tab for now" is narrowed: an albedo is now an input, for roughness only.
