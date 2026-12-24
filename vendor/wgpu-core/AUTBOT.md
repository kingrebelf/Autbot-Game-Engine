# wgpu-core 30.0.2 with one change

This is the crate as published on crates.io (licence: MIT or Apache-2.0, see `LICENSE.MIT` and `LICENSE.APACHE`), used
through `[patch.crates-io]` in the engine's `Cargo.toml`.

The change (search for "autbot" in `src/command/ray_tracing.rs`): a TLAS lists each BLAS it depends on once, not once per
instance. wgpu checks that list at every submit, twice for each pass that traces rays, so a city of 10,000 objects made
of some hundred meshes cost about a millisecond a frame for nothing.

To move to a newer wgpu: look whether it does this by itself. If so, delete this folder and the patch line; if not, copy
the new version here and make the change again. The bench timer "render submit" shows it (ray tracing on, a big city).
