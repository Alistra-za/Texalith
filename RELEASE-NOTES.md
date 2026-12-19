## 1.0.0

- **Roughness tab:** a fourth tab makes a roughness map from an albedo and optional normal, with **Base**, five amounts (**Brightness**, **Fine detail**, **Height**, **Edges**, **Crevices**), masked layers, lit 3D preview and marker-backed `<base>_roughness.png` saves.
- **Built on Tessalith 3.6:** embedded Community Shaders preview shaders (no separate `cs-shaders` folder), encoder-free `texcore` dependency, and Rust `1.100.1`.
- **Command line:** adds console binary `texalith-cli.exe` (`material`, `rnm`, `cubemap`, `roughness`, `inspect`) with `--json`, `--dry-run`, `--overwrite`, `--no-backup`, `--layers-json`, and `sdc`-compatible exit codes (`0`, `2`, `3`, `4`).
- **Code-signed executables & polish:** `texalith.exe` and `texalith-cli.exe` are code-signed; drag-and-drop works on every tab; the empty **Cubemap** tab shows the 3D ball in **3D** view; parallax soft knee stays smooth up to 100 % **Depth**; and single-pass marker verification, safer overwrite/backup handling, and lower memory/allocations speed up large maps and settled frames.

Source: https://github.com/Alistra-za/Texalith/tree/v1.0.0

Full changelog: https://github.com/Alistra-za/Texalith/blob/main/CHANGELOG.md
