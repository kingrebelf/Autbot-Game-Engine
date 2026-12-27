# wgpu-core 30.0.2 with cheaper ray tracing structures

This is the crate as published on crates.io (licence: MIT or Apache-2.0, see `LICENSE.MIT` and `LICENSE.APACHE`), used
through `[patch.crates-io]` in the engine's `Cargo.toml`. What is changed is marked "autbot" in the source
(`src/command/ray_tracing.rs`, and a field or a line in `src/ray_tracing.rs`, `src/resource.rs`,
`src/device/ray_tracing.rs`, `src/device/queue.rs`, `src/scratch.rs`,
`src/device/resource.rs`, `src/lock/rank.rs`). What a program sees is the same, errors too.

- **Submitting.** wgpu checked every instance of a top-level structure (TLAS) at each submit, once for each pass that
  traces, and gathered them again for a list only Metal reads. A TLAS that was checked is now checked again only after
  something was built, and the list is made on Metal only.
- **Building a TLAS.** The BLASes are kept in one shared list instead of three copies, the registry is locked once
  instead of once per instance, and the instances are laid out without an allocation each.
- **Scratch buffers** (`src/scratch.rs`) are kept for the next build instead of made and destroyed with each. In a full
  city each new one could take a 256 MB block from the driver and give it back every frame (Coastal City, a crowd in
  rain on a 4090).

Measured with 10,400 instances, each of another BLAS, traced in 5 passes (Mesa's software Vulkan, a cloud machine):
a frame that builds nothing went from 1.7 ms to 0.05, a frame that builds the TLAS from about 6 ms to 1.6.

To move to a newer wgpu: look whether it does this by itself. If so, delete this folder and the patch line; if not, copy
the new version here and make the changes again. The bench timers `rt build record`, `render finish` and
`render submit` show them (ray tracing on, a big city).
