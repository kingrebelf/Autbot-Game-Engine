# libmimalloc-sys 0.1.49 that can hand memory back gently

This is the crate as published on crates.io, with the memory allocator mimalloc 3 inside (both MIT, see `LICENSE.txt` and
`c_src/mimalloc/v3/LICENSE`), used through `[patch.crates-io]` in the engine's `Cargo.toml`. mimalloc 2 and the files
that are not compiled are left out. What is changed is marked "autbot", all of it in `c_src/mimalloc/v3/src/arena.c`:

- Freed memory goes back to the system in pieces of at most 4 MB, and `mi_autbot_on_purged(fn)` names a function that is
  called after each piece. The engine (`src/memory.rs`) waits there for a moment.

Why: mimalloc hands back all it holds in one go. On Windows that keeps the address space of the program locked, and
every thread that needs fresh memory meanwhile waits: 857 MB held a frame up for 60 ms (measured on a PC with an RTX
4090), although another thread did the work.

To move to a newer mimalloc: copy the new version here and make the changes again, or, if it does this by itself, delete
this folder and the patch line.
