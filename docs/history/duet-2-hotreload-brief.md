# Task brief: hot reload of the shader and the mesh (arngine-rs, spec 3.6)

You are working on `arngine-rs`, a Rust game-engine project (window, wgpu renderer, fixed-step ECS simulation). Base commit: `fa85c0c` on branch `main`. Clone `https://github.com/arnecto/arngine-rs` (public). Do not push to it.

Read first, in the clone: `CLAUDE.md` (rules, follow strictly), `docs/EXPERIMENT.md` (spec section 3, especially 3.6, and the crate decision log), `docs/JOURNAL.md`, and the existing `crates/engine/src/renderer.rs`, `assets.rs`, `window.rs`, `crates/slice/src/main.rs`. Everything in the repository is written in English (code, comments, docs, journal).

## Task
Spec 3.6: while the program runs, editing the shader file changes the rendered result within 1 second with no restart; editing/replacing the mesh file reloads the mesh within 1 second with no restart. A broken file must never crash the program: log one error line to stderr and keep the last good shader/mesh.

Files: `assets/shaders/mesh.wgsl`, `assets/meshes/slice.gltf` (+ `slice.bin`).

### Requirements
1. Use the `notify` crate (9.0.0, already in `Cargo.toml` of `engine`, not used yet). Read its source in `~/.cargo/registry/src/` before writing calls.
2. Watch the `assets` directory found by `assets::find_assets_dir()` (recursive). Detect changes to the shader file and to the glTF file and its `.bin` buffer (a mesh edit may touch either).
3. Editors save in different ways (write in place, write temp file then rename, several events per save). Debounce: collect events for a short window (about 100-150 ms) and reload once. A half-written file can be read: if a reload fails, keep the old resource, log the error, and retry on the next change event only (no busy loop).
4. Threading: `notify` delivers events on its own thread. Send them through `std::sync::mpsc` and poll the channel on the main thread (for example in `about_to_wait` / before rendering). All GPU work stays on the main thread. No async runtime, no new crates.
5. Shader reload: recreate the render pipeline from the new source. Use a wgpu validation error scope as the current code does; on failure keep the old pipeline. Improve the error message if it is cheap (for example include the compilation details), but do not spend long on it.
6. Mesh reload: reload the glTF through the existing loader, recreate vertex/index buffers, and use the new mesh and its material colour from the next frame. Keep the instance buffer and the simulation untouched. The new mesh may have a different vertex/index count.
7. Logging for measurement: on every successful reload print one line to stderr, for example `info: shader reloaded (12 ms after change detected)` / `info: mesh reloaded (...)`, where the number is the time from the first detected change event to the new resource being ready. On failure print one `error:` line.
8. If the `assets` directory cannot be found or the watcher cannot start, log one error line and run without hot reload (no panic).
9. Also look at the flake the previous implementer reported: once a run printed `could not find an assets directory` although the folder existed, then worked on re-runs (probably a network-mounted folder). Do not spend long; if you see a cheap robustness fix in `find_assets_dir`, make it and say so, otherwise just report.

## Constraints
- Allowed crates only (versions in `Cargo.lock`): winit, wgpu, glam, hecs, gltf, notify, pollster, bytemuck. No new crates.
- Safe Rust only, no `unsafe`. No `unwrap()` outside tests. Read the real source of the pinned crate versions before writing calls; do not rely on memory.
- Known lesson: never call `surface.configure` while holding an acquired frame.
- Keep the existing behaviour and the existing 17 tests passing. No platform-specific code (`cfg(target_os)`); it must work on Linux and Windows.
- Add unit tests for the parts that do not need a GPU (for example the debounce / change classification logic, kept in a separate small module so it can be tested).
- `cargo fmt --check`, `cargo clippy --all-targets` (no warnings), `cargo test` must pass.

## Verification you must do (Linux, software Vulkan is fine)
- Run the program under Xvfb with lavapipe as before. While it runs: (a) edit the shader (for example change the ambient term or multiply the colour) and show by screenshot, before/after, that the image changed within 1 s; (b) write a syntactically broken shader and confirm one error line, the previous image stays, no crash; then restore a good shader and confirm it recovers; (c) replace the mesh with a different one (for example regenerate with fewer triangles, or a cube) and show by screenshot that the mesh changed; (d) write a broken glTF and confirm one error line and no crash; (e) delete the shader file briefly and restore it. Restore all assets to their original content afterwards (do not leave modified assets in the patch).
- Report the reload latency lines you saw. Software rendering is slow, so note that latency numbers include a slow renderer.
- Not required: Windows run (the owner verifies that).

## Deliverables (in one folder)
1. `0001-*.patch` created with `git format-patch` against `fa85c0c`, applying cleanly with `git apply --check` / `git am`.
2. `REPORT.md` (English): what you did; time spent; crates used; every case where the borrow checker forced a design change (what you wanted, what the compiler said, what changed); `unsafe` count (must be 0); panics or failures; your own mistakes (invented or outdated APIs, wrong assumptions); surprises; the verification results; anything you could not verify.
3. `screenshots/` with the before/after images, and `SHA256SUMS` for all delivered files.
4. A `docs/JOURNAL.md` entry inside the patch, following the template, marked as done by Claude Duet.

When finished, tell the owner where the folder is.
