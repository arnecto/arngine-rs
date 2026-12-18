# Report: fixed-step simulation, ECS scene, instancing, headless hash

Done by Claude Duet on 2026-12-18, against base commit `9a5554e` (cloned from `https://github.com/arnecto/arngine-rs`; the bundle was not needed). Nothing was pushed.

## Deliverables in this folder
- `0001-Add-fixed-step-ECS-simulation-instanced-rendering-an.patch`: one commit made with `git format-patch -1` on top of `9a5554e`. Includes the `docs/JOURNAL.md` entry and the new initial-state paragraph in `docs/EXPERIMENT.md` section 3.5.
- `REPORT.md`: this file.
- `screenshots/`: two smoke-test captures (software Vulkan under Xvfb).
- `SHA256SUMS`: checksums of all the files above.

Checked on a fresh clone: `git apply --check` and `git am` on `9a5554e` succeed; then `cargo fmt --check`, `cargo clippy --all-targets` (0 warnings) and `cargo test` (17 tests) pass, and both headless hashes below reproduce.

## What was done
- **`engine::sim`** (new): xorshift64* exactly as in the brief (seed 12345); `hecs::World` with components `SpawnIndex`, `Position`, `Velocity`, `Scale`, `Tint`; per-entity draw order position x/y/z, velocity x/y/z, scale, tint r/g/b; one system `movement_system` (`position += velocity * dt`, then per-axis clamp to +-50 and negate the velocity component); `Simulation` (spawn, `step`, tick count, simulation time = ticks * dt); `Accumulator` (dt = 1/60 s as f32, at most 5 steps per frame; when the cap is hit and a full step is still left, the leftover time is dropped). No window, GPU or wall-clock dependency.
- **State hash**: FNV-1a 64-bit over, per entity in spawn order, the little-endian bytes of the f32 bits of position x, y, z then velocity x, y, z. hecs iteration order is not relied on: the hash query collects `(SpawnIndex, position, velocity)` and sorts by `SpawnIndex`.
- **Instanced rendering**: per-instance vertex buffer (position vec3, scale f32, tint vec3; 28-byte stride, `VertexStepMode::Instance`, shader locations 2 to 4) refilled every frame from the ECS into a reused `Vec<f32>` (no per-frame allocation once warmed up); one `draw_indexed(.., 0..instance_count)` for all entities. `assets/shaders/mesh.wgsl` (still read from disk at runtime) applies `position * scale + offset`, view/projection, Lambert plus ambient, and multiplies the material colour by the tint. The uniform block lost the per-mesh `model` matrix (28 floats now).
- **Interpolation**: not done. Each frame renders the latest simulation state.
- **Camera**: radius 150, elevation 20 degrees (kept from before), 10 degrees per second of simulation time (ticks * dt), not wall-clock. Near 0.5, far 400 (150 + cube half diagonal of about 87 + largest radius, with margin).
- **Present mode**: Fifo by default. `--no-vsync` picks Immediate if the surface supports it, else Mailbox, else Fifo, and logs `info: present mode <mode>` to stderr.
- **Command line** (hand-written parser in `crates/slice/src/main.rs`): `--entities <n>`, `--no-vsync`, `--frames <n>`, `--ticks <n> --headless-hash`, `--help`. Unknown arguments, missing or invalid values, `--frames 0`, `--headless-hash` without `--ticks`, `--ticks` without `--headless-hash`, and `--headless-hash` together with `--frames`/`--no-vsync` print the usage and exit with code 2. Those combination rules are my choices; the brief did not specify them.
- **`--frames <n>`**: renders n frames, exits, prints `frames: <k> intervals, frame time ms: average, median, p95, p99`. A frame time is the wall-clock time between consecutive rendered frames, so n frames give n - 1 intervals. Percentiles are nearest-rank (`engine::stats`, with tests).
- **`--ticks <n> --headless-hash`**: creates no window and no GPU device, runs n steps and prints `hash: <16 lowercase hex digits>`.
- **Docs**: exact initial-state and step rules added to `docs/EXPERIMENT.md` 3.5 (PRNG, draw order, f32 arithmetic, multiply-then-add without FMA). Journal entry added, marked as done by Claude Duet.
- Not touched: hot reload, window/surface code beyond passing options and the simulation, asset loading.

## Headless hashes (Linux)
| Command | Hash |
|---|---|
| `slice --ticks 1000 --headless-hash` (10,000 entities) | `d3a9a58b38f4fb59` |
| `slice --ticks 1000 --headless-hash --entities 100` | `3f4061a462b63289` |

These are **regression values recorded on Linux x86_64, not cross-platform reference values.** They are pinned in the tests `hash_1000_ticks_10000_entities_linux_regression` and `hash_1000_ticks_100_entities_linux_regression`. They were the same in debug and release builds and across repeated runs. As an extra check I wrote an independent reimplementation in Python/NumPy (float32 arithmetic, outside the repository) from the written spec; it produced the same two hashes. If Windows gives a different value, the algorithm was not tuned to match: compare first, then decide.

## Tests (17, all passing)
- `sim`: PRNG first three `next_u64` values (`0x9857fb32c9efb5e4`, `0xc0ceba4b4a71bce4`, `0x1399ce5b8adb52c4`, computed independently with Python big integers), `next_f32` range, FNV-1a known values, bounce at the positive face, bounce at the negative face on all axes, no bounce inside, initial-state ranges, accumulator cap and drop, determinism (same hash twice), and the two pinned regression hashes.
- `stats`: empty input, 1..100 (average 50.5, median 50.5, p95 95, p99 99), single value.
- `slice`: default arguments, a valid headless-hash command line, error cases.

## Environment
- Ubuntu 24.04.5 LTS, x86_64, 4 vCPU (Intel Xeon @ 2.30 GHz), no GPU.
- Rust 1.97.0 (cargo 1.97.0). The owner uses 1.98.1; edition 2024 builds fine on 1.97.0.
- System packages installed for the window smoke test: `mesa-vulkan-drivers` 25.2.8 (lavapipe software Vulkan), `libvulkan1` 1.3.275, `xvfb` 21.1.12 (was already present), `xdotool` (to drive the test), `x11-utils`, `libxkbcommon-x11-0`. Run with `DISPLAY=:99 VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json`. Building and the headless hash need no system packages beyond the Rust toolchain.
- No platform-specific code was added; nothing uses `cfg(target_os)`.

## Smoke test (window)
Debug build under Xvfb (1600x1000, no window manager) with lavapipe:
- Window opened at 1280x720 and rendered the 10,000 instanced, tinted spheres filling the cube (`screenshots/start_1280x720.png`).
- Resized to 900x500, 400x300, 1400x900, 200x120 and back to 1280x720 (sizes confirmed with `xwininfo`); rendering continued with the right aspect ratio (`screenshots/resized_400x300.png`); stderr held only the present-mode line.
- Esc (a real key press on the focused window) closed the program with exit code 0.
- `--no-vsync` selected `Immediate` on lavapipe; the default selected `Fifo`.
- Broken shader text, a missing shader file and a broken glTF file each logged one error line; the program kept running and exited normally after `--frames 20`.
- Minimize and close by the window's close button were not tested: Xvfb has no window manager.

## Frame times: not performance numbers
Lavapipe renders on the CPU, so these numbers say nothing about real performance and must not be used for section 4: release build, 10,000 entities, `--frames 10` gave about 1.4 s per frame (Fifo and Immediate alike); 100 entities gave about 27 ms per frame. They only show that `--frames` measures and prints. A 120-frame run at 10,000 entities did not finish within my 2-minute timeout for that reason.

## Time spent
About 20 minutes wall-clock (13:28 to 13:47 UTC), including reading, Linux setup, a cold dependency build (about 1.5 min for the release build), the smoke tests and this report.

## Crates
No new crates. Used: hecs 0.11.4 (first real use), glam 0.34.3, wgpu 31.0.1, winit 0.30.13, bytemuck 1.25.2, pollster 1.0.3, gltf 1.4.1. `notify` is still unused.

## Borrow-checker design changes
None. The window `App` owns the `Simulation`, steps it, and passes `&Simulation` to `Renderer::render`, which only reads it. Filling the reused instance `Vec` (a field of the renderer) while a shared query on `sim.world` is alive compiled on the first try because they are different objects.

## `unsafe`
0 blocks added.

## Panics or failures
None in the program. No `unwrap()` outside tests; `expect` is used only in tests.

## My own mistakes
- No invented or outdated crate APIs reached the compiler this time: I read the hecs 0.11.4 (query iterators yield only the query item, not `(Entity, item)`), wgpu 31.0.1 (`Surface::get_capabilities`, `VertexBufferLayout` slots as `Option`, `draw_indexed` instances range) and glam 0.34.3 sources before writing.
- Clippy flagged two nested `if let` blocks (`collapsible_if`); merged them.
- Test harness: my first smoke-test script ran a debug binary I had not built yet, and sent Esc with `xdotool key --window`, a synthetic X event that winit ignores (the window stayed open). Fixed by building first and sending a real key press to the focused window.

## Surprises and open points
- Once, a release run with `--entities 100` from the repository root logged `could not find an assets directory` and drew nothing; three re-runs right after found the assets normally. I could not reproduce or explain it; it may have been a transient read on the network-mounted folder I worked in. Worth keeping an eye on in `find_assets_dir`, but I changed nothing there.
- The instance buffer is sized to the entity count at start and grows if needed; it never shrinks.

## Not verified
- Windows build and run (no Windows machine here). The code has no platform-specific branches.
- Real-GPU behaviour and real frame times.
- Minimize/restore and the close button (no window manager under Xvfb).
- Whether Windows produces the same hashes (expected but not guaranteed; see above).
