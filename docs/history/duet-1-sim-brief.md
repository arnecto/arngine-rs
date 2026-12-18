# Task brief: fixed-step simulation, ECS scene, instancing, headless hash (arngine-rs)

You are working on `arngine-rs`, a small Rust game-engine experiment (window, wgpu renderer, simulation). Base commit: `9a5554e` on branch `main`. Clone the private repository `https://github.com/arnecto/arngine-rs` (the owner's account has access). If the clone is not possible, use the fallback `arngine-rs.bundle` in this folder (state `dc5f589`, one commit older: it differs only in the rules text of `CLAUDE.md` and `docs/EXPERIMENT.md`). Do not push to the remote. Your machine is Linux; the owner develops on Windows. The code must build and run on both with no platform-specific code branches.

Read first, in the clone: `CLAUDE.md` (rules, follow strictly), `docs/EXPERIMENT.md` (slice spec, section 3), `docs/JOURNAL.md`. Everything in the repository is written in English (code, comments, docs, journal).

## Scope (spec 3.4, 3.5, 3.7; nothing else)
Do NOT implement hot reload. Do NOT change the window/surface code beyond what is needed.

### A. Deterministic simulation (3.4, 3.5)
- Fixed timestep dt = 1/60 s (f32), accumulator pattern, at most 5 steps per frame, excess accumulated time is dropped.
- Entities live in a `hecs::World`. Components: position (vec3), velocity (vec3), scale (f32), tint (vec3). One system function steps them.
- Default entity count 10,000; `--entities <n>` overrides it.
- PRNG: xorshift64*, seed 12345. Exactly:
  ```
  state = seed
  next_u64(): x = state; x ^= x >> 12; x ^= x << 25; x ^= x >> 27; state = x; return x.wrapping_mul(0x2545F4914F6CDD1D)
  next_f32(): ((next_u64() >> 40) as f32) / 16777216.0   // in [0, 1)
  ```
- Per entity, in spawn order, draw in this exact order: position x, y, z = `(u - 0.5) * 100.0`; velocity x, y, z = `(u - 0.5) * 10.0`; scale = `0.5 + u`; tint r, g, b = `0.3 + 0.7 * u`. (This fills in details the spec left open; add this paragraph to section 3.5 of `docs/EXPERIMENT.md` in your patch.)
- Step: `position += velocity * dt`; then per axis, if position > 50.0 set position = 50.0 and negate that velocity component; if position < -50.0 set position = -50.0 and negate. No entity-entity collision.
- The camera orbits the origin at radius 150, 10 degrees per second of simulation time (simulation tick count * dt, not wall-clock). Replace the current wall-clock orbit. Make sure near/far planes cover the scene.
- The simulation code must not depend on window, GPU or wall-clock, so it can run headless.

### B. Instanced rendering (3.2)
- One draw call for all entities using the existing sphere mesh (`assets/meshes/slice.gltf`) and a per-instance vertex buffer: position, scale, tint. Update the instance buffer each frame from the ECS state (interpolation between ticks is optional; say in the report whether you did it). Tint multiplies the material colour in the shader. Extend `assets/shaders/mesh.wgsl` accordingly (shader stays loaded from disk at runtime, not `include_str!`).
- Keep existing behaviour: vsync Fifo by default, resize/minimize/close/Esc without crashes, missing or broken shader/mesh logs an error and does not panic.

### C. Command-line and verification hooks (3.7)
- `--no-vsync`: use `PresentMode::Immediate` or `Mailbox` if supported, else fall back to Fifo (log which one).
- `--frames <n>`: render n frames, then exit and print average, median, p95, p99 frame time in milliseconds.
- `--ticks <n> --headless-hash`: run n simulation steps with NO window and NO GPU, then print one line `hash: <16 lowercase hex digits>`. Hash = FNV-1a 64-bit (offset 0xcbf29ce484222325, prime 0x100000001b3) over, for each entity in spawn order, the little-endian bytes of the f32 bits of position x,y,z then velocity x,y,z. The iteration order must be deterministic and equal to spawn order (hecs iteration order is not guaranteed to match insertion order: store an index component and sort, or otherwise guarantee it).
- Parse arguments by hand (no new crates). Unknown arguments print a short usage message and exit with code 2.

## Constraints
- Allowed crates only: winit, wgpu, glam, hecs, gltf, notify, pollster, bytemuck (versions in `Cargo.lock`). No new crates.
- Safe Rust only, no `unsafe`. No `unwrap()` outside tests. Read the real source of the pinned crate versions in `~/.cargo/registry/src/` before writing calls (wgpu 31, glam 0.34, hecs 0.11 APIs differ from older versions; for example `surface.get_current_texture()` returns the enum `wgpu::CurrentSurfaceTexture`, and glam 0.34 moved the perspective and look_at functions under `glam::camera::rh`). Known lesson: never call `surface.configure` while holding an acquired frame.
- Add unit tests for the simulation (PRNG known values, bounce at the cube faces, determinism: same hash twice, hash for 1000 ticks at 10,000 entities).
- `cargo fmt`, `cargo clippy --all-targets` (no warnings), `cargo test` must pass.
- Do not push to the remote. Work in your clone and deliver a patch in this handoff folder.

## Linux requirements
- Build, test and run on your Linux machine. Report the distro, Rust version, and any system packages needed (for example for winit/wgpu: X11/Wayland and Vulkan libraries).
- If a window can be opened (X11 or Wayland), smoke-test it: it must start, render the instanced spheres, survive a resize, and close with Esc. If you cannot open a window, say so; the headless hash and tests are mandatory either way.
- Report the headless hash for `--ticks 1000` at default entities, and for `--ticks 1000 --entities 100`. The owner will compare these with the Windows result.

## Deliverables (put them in one folder)
1. `0001-*.patch` created with `git format-patch -1` (or a short series) against `9a5554e` (or `dc5f589` if you used the bundle), applying cleanly with `git apply --check` / `git am`.
2. `REPORT.md` (English): what you did; time spent; crates used; every case where the borrow checker forced a design change (what you wanted, what the compiler said, what changed); `unsafe` count (must be 0); panics or failures; your own mistakes (invented or outdated APIs, wrong assumptions); surprises; the verification results and hashes above; anything you could not verify.
3. `SHA256SUMS` for the files above.
4. A `docs/JOURNAL.md` entry inside the patch, following the template in that file, marked as done by Claude Duet.

When finished, tell the owner (or message the coordinating session about this project) where the folder is.
