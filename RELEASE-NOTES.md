## Unreleased

- **Roughness tab:** a fourth tab makes a roughness map from an albedo and optional normal, with **Base**, five amounts (**Brightness**, **Fine detail**, **Height**, **Edges**, **Crevices**), masked layers, lit 3D preview and marker-backed `<base>_roughness.png` saves.
- **Built on Tessalith 3.6:** embedded Community Shaders preview shaders (no separate `cs-shaders` folder), encoder-free `texcore` dependency, and Rust `1.100.1`.
- **Command line:** adds console binary `texalith-cli.exe` (`material`, `rnm`, `cubemap`, `roughness`, `inspect`) with `--json`, `--dry-run`, `--overwrite`, `--no-backup`, `--layers-json`, and `sdc`-compatible exit codes (`0`, `2`, `3`, `4`).
- **Polish & performance:** drag-and-drop on **RNM** and **Cubemap**, Preview panel version display, Roughness/RNM state fixes, safer overwrite/backup handling, and lower per-frame allocations.

Full changelog: https://github.com/Alistra-za/Texalith/blob/main/CHANGELOG.md
