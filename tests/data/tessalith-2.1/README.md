# What Tessalith 2.1 gave

Raw little-endian `f32`, no header, 16,384 bytes each. Written on 2026-12-18 by the tests that read them, when Texalith still built against Tessalith commit `10877c467f0d515dd8c89439f2671310a9827d32` (the last of 2.1). Tessalith has since removed the code that made them, so they cannot be made again from a current Tessalith.

| File | What it holds |
|---|---|
| `rnm_apply_ao.f32`, `rnm_apply_no_ao.f32` | `engine::rnm::blend::apply` on the job of `tests/rnm_engine.rs`: 32 x 32 texels, four floats each, with and without the bent layer's AO. |
| `from_normal_{wrap,mirror}_{ao,curvature}.f32` | `engine::from_normal::generate` on the input of `the_port_matches_tessalith_before_the_fix_and_the_march_change` (`src/from_normal/mod.rs`): every fourth texel of every fourth row of the 256 x 256 map. |

The tests compare within 1e-6. Do not regenerate these files from Texalith's own code: they are the other side of the comparison.
