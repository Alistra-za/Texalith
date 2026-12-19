# Texalith: notes for coding agents

Texalith builds PBR material maps, blended normals, roughness maps and cubemaps for Skyrim SE/AE from source PNG/EXR images. It ships a GUI (`texalith.exe`) and a console CLI (`texalith-cli.exe`) from one crate sharing the same workers, marker format and export logic. Read `README.md` for what it does and `docs/Guide.md` for user-facing behaviour. This file covers what an agent tends to get wrong.

## Layout
| Path | What it is |
|---|---|
| `src/from_normal/` | Material tab: normal → height/AO/curvature/parallax/bump master + outputs |
| `src/rnm/` | RNM tab: reoriented normal map blending with optional mask and AO |
| `src/rough/` | Roughness tab: roughness synthesis and layer mixing |
| `src/cube/` | Cubemap tab: import, adjustment and horizontal strip export |
| `src/cli/` & `src/bin/texalith-cli.rs` | Console CLI (`texalith-cli.exe`) and shared CLI subcommands |
| `src/export.rs`, `src/marker.rs`, `src/save.rs` | Overwrite checks, non-clobbering backups, PNG `iTXt` markers, save review |
| `src/preview.rs`, `src/preview_maps.rs`, `src/bundle.rs`, `src/view2d.rs` | 3D preview (`render3d`), DDS preview packing, shader cache path, 2D view |
| `tests/` | Unit/integration tests, kittest UI tests (`tests/ui.rs`), GPU tests (`tests/bundle.rs`), CLI tests (`tests/cli.rs`), `tests/alloc_frame.rs`, `tests/manifest.rs` |
| `tests/data/tessalith-2.1/` | Pinned `.f32` reference fixtures from Tessalith 2.1 |
| `tools/` | `make_icon.py` and `package-release.ps1` |

`render3d`, `nif` and `texcore` come from Tessalith at one pinned git `rev` in `Cargo.toml` (`tests/manifest.rs` enforces that all four lines match, including dev-dependency `engine`). `engine` builds C++ encoders and stays in `[dev-dependencies]` only (`tests/manifest.rs` checks this too).

## Gates
Before committing or opening a PR:
- `cargo fmt --check`
- `cargo clippy --offline --locked --all-targets -- -D warnings`
- `cargo test --offline --locked --no-fail-fast -- --test-threads=2`

Additional build/test notes:
- **Release binaries land in `target\x86_64-pc-windows-msvc\release\`**, not `target\release\`. Both `texalith.exe` and `texalith-cli.exe` are built there.
- **On Windows, set `CARGO_BUILD_JOBS=4`** when several builds run at once. Otherwise linking can fail with os error 1450 ("insufficient system resources").
- **GPU tests (`tests/bundle.rs`)** draw via wgpu (WARP software adapter in CI). Do not run the full test suite while a heavy bake is using the GPU.
- **Capture long test output to a file** and read the `test result:` lines.
- **CI (`.github/workflows/ci.yml`)** runs fmt, clippy and `cargo test --locked --no-fail-fast -- --test-threads=2` on `windows-latest`.

## Disk
Build folders fill the drive fast.
- One build folder (`target/` or `CARGO_TARGET_DIR`) serves one worktree at a time. Never give each subagent its own.
- Check free space on the build drive before a full release build or gate, and stop below ~20 GB.
- Delete a worktree's `target/` before removing the worktree.

## Hard rules
- **Pinned outputs must not drift unintentionally.** The Tessalith 2.1 `.f32` reference fixtures in `tests/data/tessalith-2.1/` and `tests/alloc_frame.rs` budgets guard correctness and per-frame allocations. Change them only on purpose with a clear reason.
- **Tests never touch the real user data folders** (such as `%LOCALAPPDATA%\Texalith\shader-cache`). Use temp dirs.
- **Tests that need the owner's game or mod data** stay `#[ignore]` and read paths from environment variables (`ROUGH_TESTDATA`, `ROUGH_SPEC_BARS`). Never hardcode machine-local paths in committed code or tests.
- **No game or mod assets in the repo**: no `.dds`, `.bsa`, `.ba2`, `.esp`, `.esm`, `.esl` or real textures. Generate fixtures in tests (the only committed binary fixtures are the synthetic `.f32` references in `tests/data/tessalith-2.1/`).
- **Never overwrite a file Texalith did not write without explicit approval.** `src/export.rs` verifies existing PNGs via `src/marker.rs` (`is_ours`), always keeps open sources and unreadable files, and saves backups to `<dir>/_sdc/texalith-backup/` using atomic non-clobbering creation (unique temp + `hard_link` / `create_new` fallback, never clobbering directories or concurrent writers). Replacing a foreign file requires explicit user approval in the GUI or `--overwrite` on the CLI.
- **Version:** `Cargo.toml` `version` follows semantic versioning (`MAJOR` breaks existing use, `MINOR` adds a backward-compatible feature, `PATCH` fixes a bug) and must match release tags `v<version>`. Bump it only on purpose.
- **Tessalith `rev` updates:** update all four lines in `Cargo.toml` together, update `CS_BUILD` in `src/bundle.rs`, update `LICENSES/community-shaders/` and `THIRD_PARTY_NOTICES.md` if the embedded shader build changed, and compare 3D preview frames before and after.

## Comments and how work is recorded
- **Documentation describes current state only.** History goes in `CHANGELOG.md`; one home per fact. Update `README.md` and `docs/Guide.md` when user-facing behaviour or CLI flags change.
- **A comment starting `shortcut:`** marks a known limit, and says when to upgrade it.
- **A comment says why or states a constraint, never what the code does or what it used to do.**
  - Keep: why it is done this way, invariants and preconditions (`// SAFETY:`, "caller holds the lock", "must run before write"), units, ranges and format facts, doc comments on public items (the contract), and warnings about a trap ("looks redundant; removing it breaks X").
  - Remove: a comment that says what the next line does, history ("changed from X", "fixed bug Y"; git holds that), and descriptions of code that lives elsewhere ("the GUI calls this after ...").
  - Implementers delete comments of the remove kinds in the functions their task already edits, in the same commit; not a sweep of the file or the repo. When unsure whether a comment carries a why, keep it. Reviewers grade comments as `CODING_STANDARDS.md` says.

## Workflow
- Release from `main` only (see `docs/RELEASE.md`).
- Commit explicit paths (never `git add -A` or `git add .`).
- Bug fixes start with a failing test. Make one commit per fix.
- **Every commit builds.** Don't split a shared-file registration from the code that uses it.
- Temporary files go in the session scratchpad, never loose in the repo root or `src/`.
- Do not modify `dist/` unless asked to run `tools/package-release.ps1`.

## Where things are
- `CODING_STANDARDS.md`: judgement rules a reviewer enforces; name it in every review dispatch.
- `README.md`: project overview, build instructions and quick start.
- `docs/Guide.md`: user guide for all four tabs and the CLI (`texalith-cli.exe`).
- `docs/RELEASE.md`: release checklist.
- `CHANGELOG.md`: user-visible change history.
- `RELEASE-NOTES.md` and `tools/release-notes.ps1`: release summary validated on `v*` tags and posted to Nexus Mods and the draft GitHub release (`tools/release-notes.tests.ps1` runs in CI).
- `tools/package-release.ps1`: builds and packages the release zip and `SHA256SUMS.txt`.
- `tools/make_icon.py`: regenerates icon files in `assets/` from `docs/assets/texalith-emblem.png`.
