# Texalith guide

For texture authors using Texalith's four tabs. It covers what to open, what each setting changes, and what **Save** writes. In the app, the **(?)** beside a setting gives the same advice.

## Make maps from a normal or height map (Material tab)

1. Click **Open a normal or height map…**, or drop the file on the window. PNG, TGA, TIFF, BMP, JPEG, WebP, EXR, HDR, PSD and DDS are read.
2. Set **Output size** and **Edges**. Leave **Edges** on **Repeats** for a tiling texture. Choose **Does not repeat** only for a crop or single photo: the wrong choice on a tile leaves a hard seam.
3. Tick the maps you want. Each section has a thumbnail, its settings behind **Show … settings**, and its own **Save** button.
4. Check each map in the 2D or 3D view.
5. Pick a folder under **Save to** and click **Save N maps**.

A normal map source reports its green direction ("Green: DirectX (guessed)"). If the bumps look like dents, set **Source green** under **Height advanced**.

| Section | Saved as | What it is | Settings |
|---|---|---|---|
| Parallax | `<base>_parallax.png` | A display map for parallax shaders, made from Height data. Ticked by default. | **Depth**, **Match the normal**, **Flat level**, **Flatten broad shapes (shared with Height)**; **Parallax advanced**: **Smooth sharp steps**, **Invert** |
| Normal | `<base>_n.png` | A normal map made from the height. Shown for a height map source only. | **Normal depth**, **Green direction** |
| AO | `<base>_ao.png` | Soft shadow that gathers in crevices; white is open. Ticked by default. | **Reach**, **AO strength**, **Surface depth** |
| Curvature | `<base>_curvature.png` | Bright edges and dark creases on grey. | **Line thickness**, **Contrast** |
| Cavity | `<base>_cavity.png` | Dark only in narrow cracks; white is open. | **Crevice width**; **Cavity advanced**: **Surface depth (shared with AO)** |
| Height data | `<base>_height.png` | The true heights, lowest black and highest white; the source for normals and other tools. Unticked by default. | **Flatten broad shapes**, **Material**, **Compare**; **Height advanced**: **Source green** |

`<base>` is the source's name without its `_n`, `_normal`, `_nrm`, `_height`, `_disp` or `_displacement` suffix.

The settings people get wrong:

- **Flat level**: keep **Mid-grey** for ordinary parallax shaders, True PBR included. Choose **White** only when the target shader treats white as flat, such as a multilayer inner layer.
- **Flatten broad shapes**: stay near 0 for rock, ground and maps whose height truly matches the normal; move toward 1 for brick, bark, weave and carved parts. **Compare** shows 0, the current value and 1 side by side.
- **Depth**: raise it if the effect is hard to see, lower it if the surface warps or swims at low angles. "Only N of 256 grey levels are used; raise Depth." means the map is too shallow to hold its detail.
- **AO strength**: leave it at 1 if your renderer has its own AO strength setting.
- **Surface depth**: raise it if AO stays nearly white. A normal map implies only shallow relief, so this is common.

The AO is estimated from the normal, not baked from a mesh. If you have a real height map, open that.

## Blend normal layers (RNM tab)

1. Click **Open base…** or drop the file on the window, and pick the base normal (`_n` or `_cnr`). Model-space normals (`_msn`) are refused. The base can be up to 8192 on a side: the blend is saved at the base's size, the 3D preview and the 2D view show an 8192 blend at 4096, and an open 8192 base or layer takes about 1 GB of memory (a mask or AO map about 270 MB). A layer, mask or AO map over 8192 on a side is refused: resize it first. Layer files beside the base whose names end in `_bump`, `_detail`, `_detailnorm` or `_bent` (also with `2`, and with `mask` for masks) are added as layers.
2. Click **Add layer** for each further layer, and choose its file.
3. Set each layer's strength. Reorder with the drag handle or the arrows: layers blend from the top down, so each layer sits over the ones above it.
4. Pick a folder under **Save to** and click **Save**. The button's hover text shows the file name.

| Layer | File it takes | What it does | Its strength |
|---|---|---|---|
| Bump | a grey height image | Its slopes become bumps over the base. | **Strength (texels)**: how tall the bumps are |
| Detail | a tangent-space normal map | Its detail is laid over the base. | **Strength** |
| Bent | a bent normal map | Leans the base toward it. | **Strength**; also **Bend mostly in shadows**, **AO map**, **Focus on crevices** |

Every layer also has:

- **Flip this layer**: turn it on if the layer's bumps look like dents next to the base's.
- **Where it applies**: a mask image limits the layer to its white parts.

On a Bent layer, **Bend mostly in shadows** uses the **AO map** so the bent normal shows most where the surface is shadowed. Without an AO map the bend is even everywhere.

The base's alpha is kept as it is. The output takes the base's name; saved into the base's own folder it becomes `<name>1.png`, so the base stays.

## Make a cubemap (Cubemap tab)

1. Click **Open source…** or drop the file on the window, and pick a panorama, cross, strip, mirror ball, angular map, photo, or one of six face files.
2. Check **Source type**. A wrong type scrambles the reflection; change it if the labelled faces in the 2D view look wrong or the image is square.
3. Set **Reflection softness** and **Brightness**. +1 stop of **Brightness** doubles the light.
4. Switch to **3D** to see the cube reflected on a ball. That ball is a vanilla environment-map material, not True PBR.
5. Pick a folder under **Save to** and click **Save**. The file is `<name>_e.png`, the six faces side by side.

**Advanced** holds the rest:

| Setting | Use it when |
|---|---|
| **Side size** | Leave it on **Auto**. Raise it only for a sharp mirror seen up close: a bigger cube costs memory and a soft reflection gains nothing. |
| **Turn**, **Mirror** | The sun or a bright window should sit elsewhere in the reflection, or writing reads backwards. |
| **Highlight rolloff**, **White point** | An HDR source clips the sun to a hard white patch. |
| **Colour strength**, **Tint** | A coloured sky tints every shiny surface, or reflections should be warmer or cooler. |
| **Ground**, **Horizon line** | The bottom of the source shows a tripod, a blank area or the wrong floor. |
| **Fix one side**, **Turn this face**, **Flip this face**, **Turn bottom cell** | One face of a cross, strip or face set is rotated or mirrored against its neighbours. |

A source larger than 8192 px on a side is halved until it fits. A panorama, angular map or photo far larger than the cube is averaged down to it first, so a small sun keeps its light at every **Side size**.

## Make a roughness map (Roughness tab)

1. Click **Open albedo…**, or drop the colour map on the window. A `<base>_n` file beside it is opened as the normal; **Choose…** under **Normal** picks another. Opening a new albedo resets the layers and settings to their defaults.
2. Under **Normal**, set **Tiling** (**Repeats** for tiling textures, **Does not repeat** for a crop or photo) and **Normal's green** (leave it on **Guess** unless bumps look like dents).
3. Switch the centre view to **3D** and set **Base**. This is the step that matters: a map at the wrong level looks wrong whatever its detail, and no setting can guess the level for you. The light does not move, so orbit the form to slide the highlight over the surface.
4. Add detail with the five amounts. Each one runs from -1 to 1 and starts at 0. Right makes that feature rougher, left makes it smoother.
5. For a texture with more than one material, click **Add layer** and give each material its own **Base**.
6. In the **2D** view, **Map** switches between **Roughness**, **Albedo** and any layer's mask; **Repeat 2x2** tiles it.
7. Pick a folder under **Save to** and click **Save**. The file is `<base>_roughness.png`.

`<base>` is the albedo's name without its `_d`, `_diffuse`, `_albedo`, `_basecolor` or `_color` suffix. The map is the albedo's size, halved until its longest side is 4096 or less. A file larger than 8192 px on a side is not opened; resize it first.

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

- **By colour**: the centre view switches to the albedo; click the material there. **Pick from the 2D view** picks again. **Tolerance** widens the mask to nearby colours; raise it if the mask has holes, lower it if it spills onto another material. **Softness** fades its edge.
- **By mask image…**: a grey image, white where the layer applies. **Invert** swaps it. **Metal in the preview** lights the white parts as metal in the 3D view; no metal map is saved.
- **Show mask** shows a layer's mask in the 2D view.

**Soften (texels at 1K)** blurs the finished map. **Lowest** and **Highest** clamp it. Community Shaders reads anything under 0.04 as 0.04.

While you hold a slider on a map larger than 1024, a smaller draft is shown and **Save** is off. The full map follows when you let go.

## Check the result (the centre view and the Preview panel)

- **3D** and **2D**, above the centre view, switch it between the lit form and the flat map.
- **Form** picks **Sphere**, **Plane**, **Cube** or **Material ball**. Drag to orbit, scroll to zoom, double-click to reset, or click **Reset view**.
- **Parallax scale** changes how deep the parallax map looks in the preview only. It is not saved.
- The **Roughness** tab binds the albedo, the normal and the roughness; **Parallax scale** is not shown there.
- **Update delay** is how long a slider in the left column must rest, while you hold it, before the maps are made again. It starts at 0.2 s and goes up to 1 s. Letting go of the slider makes the maps at once. Raise it if sliders stick on large maps; at 0 the maps are made on every move.
- **Community Shaders** names the shader build the preview draws with. That build and its default settings are part of `texalith.exe`, and Texalith never reads your own Community Shaders install: I want a map to look the same on every machine.
- **GPU** names the graphics adapter. If the graphics device is lost, Texalith restarts itself; maps that were not saved are gone.

## Saving

- Files are 16-bit PNGs. Each one records Texalith's version, the source's path and hash, and the settings, in a text chunk.
- Save runs in the background. **Save** is off and "Saving…" shows until the files are written; an 8192 blend takes a few seconds. Close the window during a save and Texalith finishes the save before it exits.
- The line under **Save** says what was written, or why nothing was. Hover a line that is cut off to read all of it.
- A file Texalith made and nobody changed is replaced without asking.
- Any other file with the same name opens **Some files will be kept**. Choose **Keep** or **Overwrite** per file; **Keep a backup in _sdc\texalith-backup** copies an overwritten file into that folder, beside the output, first.
- A file open in any tab is always kept, also when you save from another tab.

## Command line

Use `texalith-cli.exe` for PowerShell, `cmd.exe`, scripts, and agents (it is a console executable that waits synchronously and sets the exit code reliably; `texalith.exe` is the desktop GUI app):

| Subcommand | What it does |
|---|---|
| `texalith-cli material <INPUT>` | Writes Parallax, AO, Curvature, Cavity, Height data (and Normal from height). Use `--maps parallax,ao,...`, `--size`, `--edges`, `--flatten`, `--depth`, `--match-normal`, `--flat`, `--ao-reach`, `--ao-strength`, `--surface-depth`, `--line-thickness`, `--contrast`, `--crevice-width`. |
| `texalith-cli rnm <BASE>` | Auto-discovers sibling layers when neither `--layer` nor `--layers-json` is passed (and `--no-siblings` disables it). Explicit layers use `--layer kind:path[:strength=F][:flip][:mask=PATH][:ao=PATH][:use-ao\|:no-ao][:ao-power=F]` (for `bump`, `strength` is raw `k`, shown as `2k` texels in the desktop app) or `--layers-json <file-or-json>`. Always picks the first free numbered name beside the base. |
| `texalith-cli cubemap <INPUT>` | Writes `<name>_e.png` with `--source-type` (`panorama`, `v-cross`, `h-cross`, `h-strip`, `v-strip`, `mirror-ball`, `angular`, `photo`, `faces`), `--softness`, `--brightness`, `--side`, `--yaw`, `--mirror`, `--rolloff` (default `--white-point` `4.0`, valid `1.0..=64.0`; requires `--rolloff`), `--saturation`, `--tint`, `--ground-fill`, `--ground-colour`, `--horizon`, `--no-turn-bottom`, `--fix-face`. |
| `texalith-cli roughness <ALBEDO>` | Writes `<base>_roughness.png` using sibling `<base>_n` (or `--normal` / `--no-normal`), flat flags (`--base`, `--brightness`, `--fine-detail`, `--height`, `--edges-amount`, `--crevices`, `--preset dark-recessed`) or full `--layers-json <file-or-json>` (last layer must be `whole`), plus `--soften` (`0..=8`), `--lowest`, `--highest`. |
| `texalith-cli inspect <FILE>...` | Reports image dimensions, whether the file is an unmodified Texalith output (`is_ours`), and its parsed provenance marker. Non-PNG files report no marker without loading full pixels. |

Shared write options on the four generation commands: `-o/--out <DIR>`, `--overwrite` (allows replacing foreign files; open inputs are still never overwritten), `--no-backup` (skips `_sdc\texalith-backup`), `--dry-run`, and `--json`.

With `--json`, stdout carries only JSON and human messages go to stderr. Exit codes match Tessalith's `sdc`:

- `0` — success (including unchanged outputs and clean `--dry-run`)
- `2` — usage error, unreadable input, or refused file (`_msn`, oversize)
- `3` — internal error
- `4` — overwrite refused (a target file is foreign or an open input and `--overwrite` was not passed; nothing written)

Next: encode the saved PNGs to DDS with [Tessalith](https://github.com/Alistra-za/Tessalith).
