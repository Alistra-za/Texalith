# Third-party notices

Texalith (`texalith.exe`) is GPL-3.0-only (see `LICENSE`).

The licences of the Rust crates compiled into the executable, with their texts, are in `THIRD_PARTY_LICENSES.md` (generated). Regenerate with
`cargo about generate --frozen -c about.toml about.hbs -o THIRD_PARTY_LICENSES.md` (needs `cargo install cargo-about --locked --features cli`).
Where a crate offers a choice of licences, `about.toml` records the choice: MIT where offered, then Apache-2.0. No licence in the tree is incompatible with GPL-3.0.

## Shipped in the executable

- **Tessalith crates** (https://github.com/Alistra-za/Tessalith, the commit pinned in `Cargo.toml`): `render3d`, `nif` and `texcore`, GPL-3.0-or-later. Parts of Texalith's `src/from_normal` and `src/rnm` are ports of Tessalith 2.1 code. Tessalith's engine and its encoders are used by one test and are not in the executable.
- **Community Shaders shader files**, embedded by `render3d`: the 57 shader files and `SettingsDefault.json` of Community Shaders 1.9.0 (AIO build 2026-10-03), unmodified. GPL-3.0 with the Modding Exception and the GPL-3.0 Linking Exception; some files carry MIT, Apache-2.0 or Unlicense code. The licence, the exceptions, upstream's per-file table and the Unlicense text for `WetnessEffects/optimized-ggx.hlsli` are in `LICENSES/community-shaders` (`COPYING.txt`, `EXCEPTIONS.md`, `THIRD_PARTY.md`, `LICENSE-Perapechka-MIT.txt`, `LICENSE-SebH-MIT.txt`, `Unlicense-optimized-ggx.txt`). Tessalith's own per-file record for exactly these files, with the terms of the Luma Framework code in `Common/Color.hlsli`, is in its `THIRD_PARTY_NOTICES.md` at the pinned commit.
- **egui's default fonts** (`epaint_default_fonts`): Ubuntu-Light (Ubuntu Font Licence 1.0), NotoEmoji-Regular (SIL Open Font License 1.1), Hack and emoji-icon-font (MIT). The licence texts are in `THIRD_PARTY_LICENSES.md`.

## Shipped beside the executable

- The emblem (`docs/assets/texalith-emblem.png`) and the icon (`assets/texalith.ico`, `assets/texalith-256.png`) are Texalith's own, made from Tessalith's emblem by the project author.
