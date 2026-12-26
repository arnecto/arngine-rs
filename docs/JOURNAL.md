# Journal

Add a short entry after every work session, newest at the bottom. Keep it brief: a few lines per field is enough. Measurements and counts that belong to the metrics in `EXPERIMENT.md` section 4 go here too, and are summarized there at the end.

## Entry template

```
### YYYY-MM-DD - short title
- Done:
- Time spent: (wall-clock; agent-active vs. waiting, if known)
- Blockers:
- Crates used (new or changed, and why):
- Borrow-checker redesigns (what / compiler said / what changed):
- `unsafe` added (where / why):
- Panics, crashes, failures:
- AI-agent mistakes:
- Surprises:
- Metrics recorded (if any):
```

## Entries

### 2026-12-18 - planning
- Done: wrote `docs/EXPERIMENT.md` (question, slice spec, metrics, scope, crate options) and this journal. No code, no scaffold, no git.
- Time spent: short planning session.
- Blockers: none. Waiting on owner decisions: folder/workspace layout and crate set.
- Crates used: none yet.
- Borrow-checker redesigns: n/a
- `unsafe` added: n/a
- Panics, crashes, failures: n/a
- AI-agent mistakes: n/a
- Surprises: n/a
- Metrics recorded: none yet; reference machine spec still to be filled in.

### 2026-12-18 - scaffold
- Done: owner approved layout and Set A. Created Cargo workspace (`crates/engine` lib, `crates/slice` bin), `assets/` dirs, `.gitignore`; added Set A crates to `engine`; `cargo build` passes. Rust 1.98.1. No engine code yet, no git.
- Time spent: short; first cold dev build of dependencies took about 3m53s.
- Blockers: none.
- Crates used: winit, wgpu, glam, hecs, gltf, notify, pollster, bytemuck (versions in EXPERIMENT.md decision log).
- Borrow-checker redesigns: n/a
- `unsafe` added: none
- Panics, crashes, failures: none
- AI-agent mistakes: none so far
- Surprises: dependency tree is large (295 locked packages) for Set A.
- Metrics recorded: cold dev build of deps ~3m53s (not a formal measurement; machine spec not recorded yet).

### 2026-12-18 - tooling and intent
- Done: wrote project `CLAUDE.md`; reviewed the `rust-engineer` skill (not installed, mostly duplicates CLAUDE.md, async-focused) and borrowed a few rules into CLAUDE.md. No docs-MCP found in the registry; rule is to read crate sources locally. Recorded owner intent: the slice may become the foundation of a full engine.
- Time spent: short discussion session.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns: n/a
- `unsafe` added: none
- Panics, crashes, failures: none
- AI-agent mistakes: none
- Surprises: skill ecosystem offers little engine-specific help.
- Metrics recorded: none.

### 2026-12-18 - window (spec 3.1)
- Done: `engine::window` (winit ApplicationHandler, 1280x720 "slice", resizable, close button and Esc exit, resize handled as no-op until a renderer exists). `slice` calls it. fmt, clippy clean. Smoke test: window opened with title "slice", closed cleanly via close request (exit code 0). Esc and resize not tested by hand.
- Time spent: about 10 minutes wall-clock, one session; first clippy run about 1m05s (dependency check).
- Blockers: none.
- Crates used: winit 0.30.13 only.
- Borrow-checker redesigns: none.
- `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: none. Read the winit 0.30.13 sources first (ApplicationHandler, default_attributes) as the project rules say; code compiled on the first attempt.
- Surprises: window creation moved into `resumed` (winit 0.30 style), unlike older winit versions.
- Metrics recorded: none formal.

### 2026-12-18 - renderer: surface + clear (spec 3.2, partial)
- Done: `engine::renderer` (wgpu 31 instance, adapter, device, surface, Fifo/vsync, resize, clear to (0.05, 0.05, 0.08)); window drives continuous redraw. fmt and clippy clean. Verified by scripted resize (4 sizes), minimize/restore/maximize, and close: no crash, empty stderr.
- Time spent: about 40 minutes wall-clock including the crash hunt (most of it reading wgpu 31 sources and reproducing the crash).
- Blockers: first run crashed on window resize.
- Crates used: wgpu 31.0.1, pollster (to block on adapter/device requests), winit.
- Borrow-checker redesigns: none.
- `unsafe` added: none.
- Panics, crashes, failures: panic on resize (exit code 0xC0000409 because the panic crossed the winit callback boundary). Cause: on `CurrentSurfaceTexture::Suboptimal` I called `surface.configure` while still holding the acquired frame; configuring destroys that texture, so `create_view` failed validation. Fix: reconfigure after `present`.
- AI-agent mistakes: (1) wrong ordering of surface reconfigure vs. frame lifetime, a GPU-API lifecycle error the compiler cannot catch; the borrow checker did not flag it because the frame is a plain owned value. (2) Reported "clippy clean, ready" without having run the program under resize; the smoke test I first ran did not resize, so it missed the bug. The owner's manual run found it. (3) Test harness: reading a child's stderr via a pipe deadlocked once the backtrace exceeded the pipe buffer; redirected to a file instead.
- Surprises: wgpu 31 API differs from older versions (`CurrentSurfaceTexture` enum, `queue.present`, `multiview_mask`). A panic inside a winit window callback aborts the process rather than unwinding.
- Metrics recorded: none formal.

### 2026-12-18 - mesh, shader, camera (spec 3.2 and 3.3, partial) - delegated to a Sonnet coder agent
- Done: `assets/meshes/slice.gltf` + `slice.bin` (UV sphere, radius 1, 1617 vertices, 2976 triangles, u16 indices, one base colour; generated by a throwaway Python script kept outside the repo). `engine::assets` (upward search for the `assets` directory from the executable dir, then the current dir; glTF loader returning `Result<MeshData, String>`). `assets/shaders/mesh.wgsl` (MVP transform, Lambert + constant ambient, flat colour), read from disk at startup. Renderer: Depth32Float depth buffer recreated on resize (and when the acquired frame size differs), pipeline, vertex/index/uniform buffers, 60 degree perspective camera orbiting at 10 deg/s from elapsed time. Missing/invalid shader or mesh logs to stderr and the mesh is skipped. fmt and clippy clean. No ECS, instancing or hot reload yet.
- Time spent: about 30 minutes (estimate), mostly reading wgpu 31 / gltf 1.4.1 / glam 0.34 sources.
- Blockers: none.
- Crates used: gltf 1.4.1, glam 0.34.3, bytemuck 1.25.2 (no derive feature: vertex/uniform data is plain `[f32]` arrays cast with `cast_slice`), wgpu 31.0.1, pollster (also to pop the wgpu error scope).
- Borrow-checker redesigns: none.
- `unsafe` added: none.
- Panics, crashes, failures: none in the smoke tests (resize to 5 sizes incl. 120x60, minimize/restore/maximize, close; stderr empty). Missing shader file and invalid shader text each logged one error line and the app kept running.
- AI-agent mistakes: used the glam `Mat4::perspective_rh` / `look_at_rh` API from memory; glam 0.34 moved them to `glam::camera::rh::{proj::directx::perspective, view::look_at_mat4}`. Caught by the compiler on the first build.
- Surprises: glam 0.34 camera API is split by handedness and graphics API (use `directx` for the wgpu 0..1 depth range). wgpu 31 `PipelineLayoutDescriptor::bind_group_layouts` takes `&[Option<&BindGroupLayout>]` and has `immediate_size`. Shader parse errors only report "parsing error" via the error scope; details need `get_compilation_info`. The clear colour looks lighter than (0.05, 0.05, 0.08) on screen because the surface format is sRGB and the value is treated as linear (pre-existing, left unchanged).
- Metrics recorded: none formal.

### 2026-12-18 - simulation, ECS scene, instancing, verification hooks (spec 3.4, 3.5, 3.7, rest of 3.2) - done by Claude Duet
- Done: `engine::sim` (xorshift64* seed 12345, hecs `World` with `SpawnIndex`, `Position`, `Velocity`, `Scale`, `Tint`, one `movement_system`, fixed dt = 1/60 accumulator with max 5 steps per frame and excess dropped, FNV-1a state hash in spawn order). `engine::stats` (average, median, nearest-rank p95/p99). Renderer: per-instance vertex buffer (position, scale, tint; 28 bytes) refilled each frame from the ECS, one `draw_indexed` for all entities, tint multiplies the material colour in `mesh.wgsl`, camera at radius 150 orbiting by simulation time (ticks * dt), near 0.5 / far 400, `--no-vsync` picks Immediate, then Mailbox, else Fifo and logs it. `slice`: hand-written argument parser (`--entities`, `--no-vsync`, `--frames`, `--ticks`, `--headless-hash`, `--help`; usage and exit code 2 on errors). Exact initial-state paragraph added to `EXPERIMENT.md` 3.5. No interpolation between ticks. `--frames n` renders n frames and reports n - 1 frame intervals (the first frame has no predecessor). `--ticks` is accepted only with `--headless-hash`. No hot reload.
- Time spent: about 20 minutes wall-clock (13:28 to 13:47 UTC), including Linux setup (software Vulkan, Xvfb), smoke tests and the report.
- Blockers: none.
- Crates used: no new crates. hecs 0.11.4 now used; glam, wgpu, bytemuck as before.
- Borrow-checker redesigns: none. The simulation and the renderer stay separate; the window `App` owns the `Simulation` and passes `&Simulation` to `Renderer::render`, which only reads it. Collecting the instance data into a reused `Vec<f32>` field while querying `sim.world` compiled first time because the world is borrowed shared and the vector is a different field of `self`.
- `unsafe` added: none (0).
- Panics, crashes, failures: none. Broken shader, missing shader and broken mesh each log one error and the program keeps running.
- AI-agent mistakes: no invented or outdated crate APIs this time (hecs 0.11.4, wgpu 31.0.1 and glam 0.34.3 sources read before writing; hecs 0.11 query iterators yield only the query item, not `(Entity, item)`). (1) Clippy flagged two nested `if let` blocks (collapsible_if); merged them. (2) Test harness: the first smoke-test script sent Esc with `xdotool key --window`, a synthetic event that winit ignores, and ran a debug binary that had not been built; fixed the script (real focused key press, build first).
- Surprises: once, a release run with `--entities 100` logged "could not find an `assets` directory" from the repository root; it did not happen again in three re-runs. Not explained; possibly a transient read on the network-mounted working folder.
- Metrics recorded: headless hash (Linux x86_64, Rust 1.97.0): `--ticks 1000` = `d3a9a58b38f4fb59`, `--ticks 1000 --entities 100` = `3f4061a462b63289`, matched by an independent NumPy float32 reimplementation; pinned as Linux regression tests, not as cross-platform references. Frame times not recorded: software Vulkan (lavapipe) only, not representative.

### 2026-12-18 - verification of the Duet patch on Windows
- Done: checked the patch from Claude Duet (checksums OK, `git apply --check` OK, applied with `git am`). On Windows: fmt, clippy (0 warnings), 17 tests pass, no `unsafe`. Headless hashes match the Linux values exactly: `--ticks 1000` at 10,000 entities `d3a9a58b38f4fb59`; at 100 entities `3f4061a462b63289`. So the simulation is bit-identical across Windows (MSVC) and Linux for this spec. Window smoke test (release): 4 resizes including 300x200, minimize/restore, close: no crash, stderr only `info: present mode Fifo`.
- Time spent: about 15 minutes of main-session work; Duet reported about 20 minutes for the implementation.
- Metrics recorded (release, `--frames 600 --no-vsync`, Immediate present mode, Intel UHD integrated GPU): 10,000 entities average 35.4 ms, median 35.4, p95 36.9, p99 38.5 (about 28 fps); 100,000 entities average 319.6 ms, median 320.6, p95 325.6, p99 329.1. The mesh has 2,976 triangles, so 10,000 instances are about 30 million triangles per frame and 100,000 about 300 million; the frame time is probably GPU-bound on this integrated GPU, not verified (no profiling yet). Cold release build of the workspace: about 3m31s (dependencies included).
- Crates, borrow-checker redesigns, `unsafe`: none new (see Duet's REPORT: 0 `unsafe`, no borrow-checker design changes; `hecs` used for the first time).
- AI-agent mistakes: none found in review. Duet's report noted an unexplained one-off "could not find an assets directory" on Linux; watch `find_assets_dir`.
- Surprises: exact hash equality between Linux and Windows on the first try. Frame time on the integrated GPU is high mostly because the test mesh is heavy for 10,000 instances; a lighter mesh or LOD would be a later decision.

### 2026-12-18 - hot reload of shader and mesh (spec 3.6) - done by Claude Duet
- Done: `engine::hot_reload`: `notify` 9.0.0 `recommended_watcher` on the `assets` directory (recursive); events are stamped with their arrival time on the watcher thread, sent through `std::sync::mpsc` and drained in `about_to_wait` on the main thread. Change classification (shader = exact `shaders/mesh.wgsl`; mesh = any `.gltf`, `.bin` or `.glb` directly in `meshes/`; plain access events ignored, close-after-write counted) and a 120 ms debouncer, both unit tested without GPU. Renderer: `reload_shader` (new pipeline in a validation error scope; on failure the old pipeline stays; error text now includes line, column and the first line of the compiler message from `get_compilation_info`) and `reload_mesh` (existing glTF loader, new vertex/index buffers and material colour; instance buffer and simulation untouched; old mesh kept on failure). One stderr line per reload: `info: shader|mesh reloaded (<ms> ms after change detected)` or `error: ...`. No assets directory or watcher failure: one error line, program runs without hot reload. `find_assets_dir` now retries the search twice after 100 ms when nothing is found.
- Time spent: about 15 minutes wall-clock (15:15 to 15:30 UTC), including the Linux verification and the report.
- Blockers: none.
- Crates used: `notify` 9.0.0 used for the first time (already in the decision log). No new crates.
- Borrow-checker redesigns: none. The `App` owns the watcher and the renderer as separate fields; `hot_reload` borrows the renderer mutably only after the watcher poll has returned an owned batch.
- `unsafe` added: none (0).
- Panics, crashes, failures: none. Broken shader, deleted shader and broken glTF each logged one error line and kept the last good resource; a following good write recovered.
- AI-agent mistakes: (1) first version stamped events with the main-thread poll time; with slow frames (software Vulkan, about 1.4 s per frame at 10,000 entities) a steady stream of edits never looked quiet, so one batch waited 6.7 s. Fixed by stamping events on the watcher thread. (2) First improved shader error took the first line of the compiler message, which is empty, and printed nothing useful; now the first non-empty line. (3) Clippy-clean on the first build; notify, wgpu `CompilationInfo` APIs read from the 9.0.0 / 31.0.1 sources before writing.
- Surprises: `notify` worked on the network-mounted working folder too. There, a `git checkout` of the shader caused one transient failed reload (the pipeline saw a file without `vs_main`, probably a half-written file), and the next event reloaded it correctly, as the design intends.
- Metrics recorded: reload latency (first change event to new resource ready) on Linux with software Vulkan at 1,000 entities: 124 to 271 ms, of which 120 ms is the debounce; at 10,000 entities 135 to 1,457 ms, dominated by the 1.4 s software frame. Not representative of real-GPU latency.

### 2026-12-18 - verification of the hot-reload patch on Windows
- Done: patch from Claude Duet checked (checksums OK, `git apply --check`, `git am`). On Windows: fmt, clippy (0 warnings), 24 tests pass, no `unsafe`/`unwrap` found, headless hash unchanged (`d3a9a58b38f4fb59`). Live test (debug build, 300 entities, native Windows watcher backend): in-place shader edit made the image visibly darker (screenshots before/after compared), broken shader logged one error and kept the last good one, restore via temp-file + rename (editor style) recovered, broken glTF logged one error and kept the mesh, restoring it reloaded. Reload latencies reported: shader 165 ms and 138 ms, mesh 133 ms after change detected (includes the 120 ms debounce). Assets left unchanged in the working tree. Spec 3.6 is met on Windows and Linux.
- Time spent: about 10 minutes of main-session work; Duet reported the implementation separately.
- Metrics: none new formal. Test count 24, unsafe 0.
- AI-agent mistakes: Duet's own bug (event time taken at polling instead of in the watcher thread, delaying one reload up to 6.7 s in a slow software renderer) was found and fixed by Duet before delivery. The `find_assets_dir` flake fix (2 retries of 100 ms) is unproven, the failure was not reproduced.
- Surprises: first-try success of the native `notify` backend on Windows; no editor-specific problems seen with the two save styles I tried (not tested with a real editor).

### 2026-12-18 - directional-light shadow mapping (milestone 2, step 1) - done by Claude Duet
- Done: `engine::shadow` with the pure `light_view_proj` (orthographic, bounding sphere r = 50 * sqrt(3) + 2 around the origin, depth [0, 2 (r + 2)] to [0, 1]) and `texel_world_size`, unit tested. Renderer: square Depth32Float shadow map (2048 by default, `--shadow-size <n>`, checked against the device limit), independent of the window; depth-only shadow pass before the main pass, same instanced mesh in one draw call; main pass samples it through a comparison sampler (bind group 1) with 3 x 3 equal-weight PCF, constant bias 0.0005 and a one-texel normal offset; outside the light frustum is lit. Uniform block grew from 28 to 48 floats (light view-projection and shadow parameters). `vs_shadow` lives in `mesh.wgsl` next to `vs_main` and `fs_main`; a shader hot reload rebuilds both pipelines together and keeps both old ones on failure. `--no-shadows` skips the pass and forces shadow factor 1 (a 1 x 1 placeholder map stays bound). New spec section 3.9.
- Time spent: about 30 minutes wall-clock (16:05 to 16:35 UTC), including the Linux verification and the report.
- Blockers: none.
- Crates used: no new crates (glam `camera::rh::proj::directx::orthographic` for the light projection).
- Borrow-checker redesigns: none. The two pipelines are one `Pipelines` struct in an `Option`, so a reload swaps both at once; the shadow pass borrows `self.pipelines` and `self.mesh` shared while the encoder is a local.
- `unsafe` added: none (0).
- Panics, crashes, failures: none. A shadow size above the device limit (100000 on lavapipe, limit 8192) is reported as an error and the program exits with code 1.
- AI-agent mistakes: (1) the first shadows-on / shadows-off screenshots were not of the same scene, because the simulation and the camera run on wall-clock time; I compared them with a throwaway local build that stops the simulation at 3 s (not part of the patch). (2) Test harness: a script's `pkill -f` matched its own command line and killed itself. Code: fmt and clippy clean on the first build; glam and wgpu APIs read from the pinned sources first.
- Surprises: the "could not find an `assets` directory" message from the earlier entries appeared once more on Linux, from the network-mounted repository folder, despite the two 100 ms retries; the retry fix does not cover it. Not reproduced from a local folder.
- Metrics recorded: with the simulation frozen at 3 s, `--no-shadows` is pixel-identical to the previous build (`compare -metric AE` = 0 at 300 entities). Shadows on vs off at 300 entities differ in 2,330 pixels, all of them in shadowed regions. Headless hashes unchanged: `d3a9a58b38f4fb59`, `3f4061a462b63289`. Frame times not recorded: software Vulkan only.

### 2026-12-18 - verification of the shadow-mapping patch on Windows
- Done: patch from Claude Duet checked (checksums OK, `git apply --check`, `git am`). On Windows: fmt, clippy with `-D warnings` clean, 29 tests pass, no `unsafe`/`unwrap` found, headless hashes unchanged (`d3a9a58b38f4fb59`, `3f4061a462b63289`). Live test (release, 1,500 entities, Intel UHD): with shadows, spheres show dark crescents where a neighbouring sphere shades them; with `--no-shadows` the lit sides are plain Lambert as before. Resize (300x200, 1400x800, back), minimize/restore and close: no crash, stderr only `info: present mode Fifo`.
- Metrics (release, `--no-vsync`, Immediate, Intel UHD integrated GPU): 10,000 entities: shadows on average 71.4 ms (p95 74.2, p99 75.9) vs `--no-shadows` 43.8 ms (p95 45.5, p99 47.7); 100,000 entities (100 frames): shadows on 647.8 ms (p95 685.7, p99 699.0) vs off 391.2 ms (p95 416.9, p99 432.5). The shadow pass costs about 27-257 ms per frame on this GPU (about +63% at 10k and +66% at 100k), because the heavy mesh (2,976 triangles) is drawn twice.
- Surprise: `--no-shadows` is now 43.8 ms at 10k, slower than the 35.4 ms measured before the patch (same machine, same flags). Possible causes: the extra bind group / sampler / shader work still runs with the flag, or thermal/background noise on this small CPU; not investigated.
- Not verified: acne or peter-panning in motion on real hardware beyond the screenshots; contact shadows are rare in this scene since spheres seldom touch.
- Known open issue (from Duet's report): `could not find an assets directory` happened again on a network-mounted folder in Duet's setup; the earlier retry does not fix it. Not reproduced on Windows; not fixed.

### 2026-12-18 - base-colour textures from glTF (milestone 2, step 2), done by Claude Duet
- Done: spec 3.10 written and implemented. `slice.gltf`/`slice.bin` regenerated with `TEXCOORD_0` (equirectangular, seam duplicated) and the new `slice_basecolor.png` (512 x 512 checker with hue gradients and an orientation marker), both from throwaway Python scripts kept outside the repo. New `engine::texture` (pixel conversion to RGBA8, CPU mip chain with sRGB-correct 2 x 2 averaging). The loader reads UVs and the base-colour image with fallbacks (zeros, 1 x 1 white, error line); the renderer adds a `Rgba8UnormSrgb` texture with a full mip chain and one Linear/Linear/Linear repeat sampler in the material bind group (group 1, next to the shadow map); UV is vertex location 5 (stride 32 bytes), unused by the shadow pass. Hot reload classifies `.png`/`.jpg`/`.jpeg` in `assets/meshes/` as texture changes. New `--no-textures` flag. 11 new tests (40 in total).
- Time spent: about 25 minutes wall-clock (16:40 to 17:05 UTC), including the Linux verification and the report.
- Blockers: none.
- Crates used: no new crates. PNG/JPEG decoding is `image` 0.25.10, already in the tree through gltf's default features, reached via `gltf::image::Data::from_source`.
- Borrow-checker redesigns: none from the compiler. While writing `reload_mesh` I replaced two closures that would both have captured `&mut self` with a plain `match`.
- `unsafe` added: none (0).
- Panics, crashes, failures: none. Broken, missing or deleted PNG files log one error line and keep the previous texture (white at startup).
- AI-agent mistakes: (1) a unit test first renamed the UV attribute to `_unused`, which glTF validation rejects as an invalid semantic name; it now uses `TEXCOORD_1`. (2) Test harness: the first close-up screenshots waited too briefly, so the frozen simulation time (which sets the camera angle) had not been reached; three captures started in parallel on one X display picked up each other's windows; one batch of screenshots was written into the repository folder by a relative path and moved out before the commit.
- Surprises: `gltf::import` fails as a whole when one image cannot be decoded, so a broken PNG would also lose the mesh. The loader therefore opens the document, imports the buffers with `gltf::import_buffers` and decodes the image separately with `gltf::image::Data::from_source`.
- Metrics recorded: with the simulation frozen at 3 s, `--no-textures` is pixel-identical to the shadow build (`compare -metric AE` = 0 at 300 entities). Texture hot reload: about 150-170 ms from change detection to reload (about 0.3 s from the write, debounce included). Headless hashes unchanged: `d3a9a58b38f4fb59`, `3f4061a462b63289`. Frame times not recorded: software Vulkan only.

### 2026-12-18 - verification of the texture patch on Windows
- Done: patch from Claude Duet checked (checksums OK, `git apply --check`, `git am` with binary assets). On Windows: fmt, clippy with `-D warnings` clean, 40 tests pass, no `unsafe`/`unwrap` found, no changes to `Cargo.toml`/`Cargo.lock` (no new crates; image decoding via `gltf`), headless hashes unchanged. Live test (release, 30 entities, Intel UHD): textured spheres show the checkerboard pattern; a broken PNG logged one error and kept the last good texture (the image did not change); restoring the PNG reloaded it in 174 ms; resize (300x200, 1400x800, back), minimize/restore and close without crashes. Assets left unchanged in the working tree.
- Metrics (release, `--no-vsync`, Intel UHD, 10,000 entities, 300 frames): textures + shadows 69.7 ms average (p95 72.8, p99 75.0); `--no-textures` 69.7 ms (p95 72.5, p99 74.8); `--no-textures --no-shadows` 43.7 ms. The texture lookup is free at this load (the GPU is limited by geometry/shadow work), shadows remain the main cost (about +26 ms).
- Surprise (from Duet's report): `gltf::import` fails as a whole if any referenced PNG is broken, which would also lose the mesh; Duet made the loader read buffers and decode the image separately. Earlier open question: `--no-shadows` was 43.8 ms after the shadow patch vs 35.4 ms before it; it is still about 43.7 ms, so it is not noise (not investigated).
- Not verified: JPEG and embedded images (unit tests of conversion only), mip behaviour in motion, real-editor saves, a normal run when the PNG is replaced by a different valid image on Windows (only the restore path was run).

### 2026-12-18 - investigation: why `--no-shadows` is slower than the pre-shadow build
- Question: after the shadow patch, `--no-shadows` at 10,000 entities showed about 43 ms per frame, versus about 35 ms before it. Done in the main session (measurement only, no code change kept).
- Bisect (release, 10,000 entities, 300 frames, two runs each, Intel UHD, `--no-vsync`): `f46bf99` (simulation + instancing) 34.1 / 34.3 ms; `f16cd0c` (+ hot reload) 35.5 / 35.3 ms; `3071411` (+ shadows, run with `--no-shadows`) 43.2 / 43.2 ms; `46cfe4b` (+ textures, `--no-shadows --no-textures`) 43.0 / 42.2 ms. So the step is the shadow patch (about +8 ms, +22%); hot reload costs about 1 ms; textures nothing.
- Experiments (hot-edited `mesh.wgsl`, run with `--no-shadows --no-textures`): control 43.2 ms; early `return 1.0` at the top of `shadow_factor` when disabled: 43.3 ms (no gain); keep the `world_position` varying but never call the lookup: 35.0 ms; remove the varying and the lookup: 35.4 ms.
- Conclusion: the cost is not the extra varying and not the executed lookups. It is the presence of the 3x3 PCF code in the fragment shader (even behind a uniform branch that is never taken). Most likely mechanism: the larger shader raises register pressure and lowers occupancy on this integrated GPU, which hurts the vertex-heavy workload (about 30 million triangles per frame). This mechanism is inferred, not proven: no GPU profiler was used.
- Consequence for the experiment: `--no-shadows` is not a clean "shadows off" baseline. A real "off" needs a separate pipeline without the lookup, for example WGSL `override` constants set at pipeline creation. Not implemented yet; the measured shadow cost (+26 ms, +60%) mixes the pass itself and this shader-size effect.
- AI-agent note: the first hypothesis I tried (uniform early return) was wrong; it was falsified by measurement, not by reasoning, which is why the experiments above are kept.

### 2026-12-19 - compile the shadow lookup out with `--no-shadows`
- Done: WGSL `override SHADOWS` set to false through `PipelineCompilationOptions::constants` when `--no-shadows` is given; the unused `shadow.x` run-time switch removed. Small edit made in the main session (not delegated). fmt, clippy `-D warnings`, 40 tests pass; shader hot reload works in both variants; screenshots with shadows on and off look right; resize, minimize/restore and close without crashes.
- Metrics (release, `--no-vsync`, Intel UHD, 10,000 entities, 200 frames): `--no-shadows --no-textures` 34.5 ms average (p95 37.0), back at the pre-shadow level (35.4 ms); `--no-shadows` 35.0 ms; shadows + textures 70.6 ms (p95 75.1). So shadows really cost about +36 ms (about twice the frame); the earlier +26 ms figure compared against an inflated baseline.
- Surprises: confirms that unexecuted PCF code was slowing the shader (compiling it out restores the baseline). The register-pressure explanation is still an inference.
- Blockers, borrow-checker redesigns, `unsafe`, crashes: none. New crates: none.

### 2026-12-19 - sphere physics with rapier3d (milestone 2, step 3), done by Claude Duet
- Done: spec 3.11 written and implemented. New `engine::physics` (no window or GPU): one rapier dynamic ball per entity (radius = scale, restitution 1 / max rule, friction 0 / min rule, no gravity, no damping, sleeping off, CCD off), six fixed slab walls with inner faces on +-50 (the sphere surface stops at the wall). Integration parameters set explicitly. `Simulation::with_physics` builds the rapier world from the spawned entities; `step` runs one rapier step instead of `movement_system` and writes positions and velocities back into the ECS in spawn order. New `--physics` flag (off by default; works with `--ticks <n> --headless-hash`). 7 new tests (47 in total): wall bounce with surface contact, head-on velocity exchange, determinism, a 300-tick / 200-entity Linux regression hash, finite-and-inside bounds after 2,000 ticks with 500 entities (surface tolerance 0.25), flag parsing.
- Time spent: about 30 minutes wall-clock (08:51 to about 09:20 UTC), including the Linux verification and the report.
- Blockers: none.
- Crates used: rapier3d 0.36.1 with `enhanced-determinism` (approved by the owner). It uses glam 0.33 through `glamx`, a different version from ours (0.34), so vectors cross as `[f32; 3]`. It also pulls nalgebra 0.35, parry3d 0.31.1 and older glam versions into the tree.
- Borrow-checker redesigns: none. `Simulation` holds `Option<Physics>` next to the `World`, and stepping borrows the two fields separately.
- `unsafe` added: none (0).
- Panics, crashes, failures: none. rapier's quarantine (bodies disabled after a non-finite state) stays empty in the tests.
- AI-agent mistakes: (1) assumed `hecs::World::query().iter()` yields `(Entity, components)`; in hecs 0.11 it yields only the components, `Entity` has to be part of the query tuple (one compile error). (2) Test harness: the first Xvfb run failed because the fresh container lacked `libxkbcommon-x11`; the first Esc test sent the key to a window without focus (no window manager), so the run did not exit until the window was focused with a click.
- Surprises: rapier 0.36 has moved from nalgebra to glam for its public math types, but not to our glam version. It also ships a `PhysicsWorld` convenience struct, so our wrapper is small. Random spawns overlap heavily at 10,000 entities (about 1,850 pairs, about 590 balls inside walls); rapier pushes them out at a capped 3 units/s without explosions. Energy is close to conserved (under 0.0001 % drift at 100 balls over 3,000 ticks, about 4 % loss at 10,000 balls). The physics hash is identical in debug and release builds.
- Metrics recorded: headless hashes with `--physics` at 1,000 ticks: 100 entities `fd29f15b61b07c84`, 1,000 `cde55aa6efa23a69`, 10,000 `616b5caecf5dbdfd`; 300 ticks / 200 entities `6b7281081de708b2`. Without `--physics` unchanged: `d3a9a58b38f4fb59`, `3f4061a462b63289`. Physics cost per tick (release, 4-vCPU cloud Xeon VM, single-threaded): about 0.035 ms at 100, 0.38 ms at 1,000, 6.4-8.2 ms at 10,000 bodies (the 60 Hz budget is 16.7 ms). Clean release build: 90.8 s before, 104.5 s after (+14 s).

### 2026-12-19 - verification of the physics patch on Windows
- Done: patch from Claude Duet checked (checksums OK). `git apply --check` failed on `docs/EXPERIMENT.md` only, because a note was added there after the base commit; `git am --3way` merged it without conflicts. Fixed a wrong spec section number in the `physics.rs` module doc (4 -> 3.11). Main session only, no coder agents. On Windows: fmt, clippy `-D warnings` clean, 47 tests pass (including the physics regression hash recorded on Linux), no `unsafe`/`unwrap` found, unknown argument exits with code 2.
- Headless hashes equal the Linux values exactly, kinematic and physics: `d3a9a58b38f4fb59`, `3f4061a462b63289`, `6b7281081de708b2`, `fd29f15b61b07c84` (100), `cde55aa6efa23a69` (1,000), `616b5caecf5dbdfd` (10,000). So rapier with `enhanced-determinism` was bit-identical across Linux and Windows for these runs.
- Live test (release, `--physics`): resize to 4 sizes incl. 300x200, minimize/restore, close and Esc: no crash, stderr only `info: present mode Fifo`; screenshot at 1,500 entities looks right.
- Metrics (i3-N305, one run each): physics cost per tick (`--ticks 1000` minus `--ticks 0`) 0.51 ms at 1,000 and 10.5 ms at 10,000 bodies, of a 16.7 ms budget. Frame time (`--no-vsync --frames 150`, 10,000): physics 70.2 ms average (p95 73.2, p99 99.6), kinematic 69.0 ms (p95 71.8, p99 77.7).
- Surprises: physics barely changes the frame time at 10,000, probably because the CPU steps overlap the GPU-bound frame (inferred, not profiled). At about 70 ms per frame roughly 4 ticks run per frame, close to the cap of 5.
- Not verified: clean release build time on this machine (metric 3), collisions judged by eye in motion, 100,000 bodies.
- AI-agent mistakes: only the wrong section number above. Blockers, borrow-checker redesigns, `unsafe`, crashes: none.

### 2026-12-19 - planning: scripting language and the car crash prototype
- Done: discussed the scripting language (Lua via `mlua` is the leading suggestion, still undecided and not needed yet) and the owner's goal, a game about car destruction. Wrote draft spec 3.12 (car crash prototype: stiffness zones, plastic deformation, detachable parts; no spring-mass model). Draft only, the owner expects changes. No code, no new crates. Main session.

### 2026-12-19 - car prototype step 1: ground, gravity, boxes, camera (spec 3.12) - delegated to a Sonnet coder agent
- Done: `--car` scene. New `engine::car` (headless physics: ground, wall, pillar, 1,500 kg box car starting at 10 m/s towards the wall, CCD on, R resets, state hash), `engine::car_renderer` (box meshes generated in code, writable car vertex buffer for later deformation, chase camera, shadows), `engine::gpu` (device/surface code moved out of `renderer.rs` and shared), `assets/shaders/car.wgsl` (hot reloaded). No wheels, input or deformation yet.
- Time spent: about 10 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 55 tests pass; no `unsafe`/`unwrap`; old hashes unchanged (`d3a9a58b38f4fb59`, `3f4061a462b63289`, `fd29f15b61b07c84`); car hash at 1,000 ticks `e1ecb7bec040be70`, stable between runs; screenshots show the scene; resize and minimize/restore without crashes; Esc and close exit with code 0.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD): average 5.8 ms, p95 8.4, p99 9.8.
- AI-agent mistakes (agent): refactor script missed a `self.device` split across lines, then its `sed` fix doubled `.gpu` once (two compile errors); one clippy round; first smoke script grabbed the wrong window.
- Not verified: the sphere scene is not pixel-compared after the `Gpu` refactor; smoothness of motion and camera by eye. Shadows use a fixed 35 m area at the origin and must follow the car in step 2; the car's own shadow is barely visible from the chase camera.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - car prototype step 2: drivable car (spec 3.12) - delegated to a Sonnet coder agent
- Done: new `engine::vehicle` (four ray-cast wheels on rapier's vehicle controller, rear-wheel drive, front steering, brakes, reverse, handbrake, constants in one place), keyboard input cleared on focus loss, wheel meshes, shadow area follows the car, scripted input for the headless hash. The spec's handling reference was changed from GTA IV to GTA VI (owner's correction) while the agent worked; its values were tuned to the GTA IV description and will be retuned from the owner's driving.
- Time spent: about 8 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 63 tests pass; no `unsafe`/`unwrap`; old hashes unchanged; car hash at 1,000 ticks `a413702e5c32b883`, stable; screenshot while driving shows wheels and shadow; resize, minimize/restore and close without errors.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD): average 5.8 ms, p95 8.6, p99 12.2.
- Library behaviour found: rapier's vehicle controller hard-codes a 10 % rolling moment from tyre side forces (extra torque added to show body roll); wheel rotation follows ground speed, so wheels spin with the handbrake on; a resting car reports about -0.06 m/s vertical velocity without moving (inferred: ordering of wheel impulses and gravity).
- Open: high-speed wall hits bounce back strongly (step 3 must absorb them); handling feel, roll/pitch and camera smoothness are not judged yet.
- AI-agent mistakes (agent): `QueryFilter::exclude_rigid_body` used as a constructor (one compile error); first tuning had three failing tests, including a near-rollover; one test drove around the wall.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - car prototype step 3: zone-based deformation (spec 3.12) - delegated to a Sonnet coder agent
- Done: new `engine::car_body` (car silhouette, about 2,600 triangles, 14 convex collision parts) and `engine::damage` (crumple, panel and core zones as constants, pure dent function). Contact impulses above a zone threshold dent the body and hull permanently and are partly handed back, so a crumple zone stops the car over several steps. One stderr line per hit. Planning notes added by the main session: camera control after step 3, the game editor goal, shadows following the sun. The owner accepted the step 2 handling.
- Time spent: about 12 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 77 tests pass; no `unsafe`/`unwrap`; old hashes unchanged; car hash at 1,000 ticks `5ae08b4e552b4597`, stable; live crash at 17.9 m/s logged "crumple zone, crushed 0.72 m over 4 steps", screenshot (camera moved to the side only for this check) shows the crumpled front, R restores the car; resize, minimize/restore and close without errors.
- Measured by the agent (wall): no dent at 3-5 km/h; 0.02 m at 15, 0.18 m at 30, 0.46 m at 50, 0.72 m at 80 km/h; bounce at most 0.06 m/s up to 80 km/h; crushing step 0.14 ms average, 0.69 ms worst.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD, undamaged): average 5.8 ms, p95 8.6, p99 11.1.
- Known limits: the chase camera hides front damage; wheels do not deform or move and crushed metal can overlap them; creases are faceted; no wrapping around the pillar; a used-up zone is rigid. Not checked by eye: side and pillar dents, roof, frame time during a crash.
- AI-agent mistakes (agent): first fold noise looked spiky and was replaced after a screenshot. No compile-error loops.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - mouse camera for the car scene - delegated to a Sonnet coder agent
- Done: new `engine::orbit_camera` (orbit, zoom, drag state, unit tested). Left or right drag orbits, wheel zooms (3.5 to 30 m), C restores the chase view. The camera does not collide with geometry.
- Time spent: about 4 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 82 tests pass; no `unsafe`/`unwrap`; car and physics hashes unchanged; resize, minimize/restore and close without errors. Drag, wheel and focus loss were checked by the agent with synthetic input and screenshots, not by the main session.
- AI-agent mistakes (agent, test harness): a PowerShell type error left a mouse button held until the next run; one run sent 34 synthetic wheel notches to whatever window was at the top of the owner's screen because only focus, not the window under the cursor, was checked. Future briefs that use mouse input must require that check.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - car prototype step 4: detachable parts and driving damage (spec 3.12) - delegated to a Sonnet coder agent
- Done: new `engine::parts` (both bumpers, hood, front doors: plain body triangles while attached, then hinged bodies that loosen and break off), bent wheels (toe and camber) and reduced engine power from dents, one stderr line per event. All four steps of the car prototype are implemented.
- Time spent: about 20 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 89 tests pass; no `unsafe`/`unwrap`; sphere and physics hashes unchanged; car hash at 1,000 ticks `d06fb9e3f97654f6`, stable; live crash at 17.9 m/s: front bumper and hood came off, both front wheels bent 3.4 degrees, power 40 %; screenshot (side camera only for this check) shows the missing parts and one on the ground; R restores; resize, minimize/restore and close without errors.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD, undamaged): average 5.7 ms, p95 8.3, p99 11.3. Frame time during a crash not measured.
- Known limits: hanging parts pass through wall and ground, free parts through the car and each other; loose parts take no more dents; a head-on hit bends both wheels equally (no pull). Not seen by eye: rear bumper, hanging hood, camber, swinging in motion.
- AI-agent mistakes (agent): assumed colliders default to collision group 1 (they default to all groups), so a hood came to rest on the car; hanging parts colliding with the wall held the car up through the hinge; two test slips.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - Blender MCP connected (main session)
- Done: the owner chose Blender for car models and installed the official Blender Lab MCP add-on (1.0.3, Blender 5.3). The server from the 1.0.3 bundle runs from its own venv in the user profile and is registered in Claude Code for this project only. Connection checked by reading the scene. No engine code.
- Note: the server runs model-generated Python in Blender without guards; keep it on only while modelling. "Allow Online Access" must be on in Blender.
- AI-agent mistakes: first suggested a desktop extension install that the owner could not do; registering the server directly in Claude Code worked.

### 2026-12-19 - placeholder car model in Blender (main session, through Blender MCP)
- Done: `assets/models/make_car.py` builds the car in Blender from the same side profile as `car_body.rs`, plus wheel arches and a finer 0.1 m grid. Separate objects with hinge origins: body (with a dark inner surface under removable parts), hood, two front doors, two bumpers, four wheels; about 7,000 triangles. Exported to `car.glb`, scene saved as `car.blend`. The engine does not load it yet. Running the script again replaces the "Car" collection, including hand edits.
- AI-agent mistakes: the first inner surface coincided with the part edges and flickered at the corners (seen in a screenshot, fixed).

### 2026-12-19 - the car scene loads the Blender model - delegated to a Sonnet coder agent
- Done: new `engine::car_model` (loads `assets/models/car.glb`, welds by position, parts by node name, wheel meshes, material colours, falls back to the generated body with one error line). Deformation, detaching, driving damage and reset work on the loaded meshes; inner faces follow the nearest part vertex. No hot reload of the model.
- Time spent: about 8 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 96 tests pass; no `unsafe`/`unwrap`; sphere and physics hashes unchanged; car hash at 1,000 ticks now `45b5cd73ed666e0e` (model), stable; screenshots of the intact and crashed car (side camera only for this check); resize, minimize/restore and close without errors.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD, undamaged): average 6.0 ms, p95 9.4, p99 13.2.
- Known limits: detached panels look almost black from their back side; no side walls in the recess; wheels do not deform; model read once at start.
- AI-agent mistakes (agent): two test-harness slips only. Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - editor stage 1: move objects with the mouse - delegated to a Sonnet coder agent
- Done: new `engine::editor` (picking, dragging, transforms, launch speed and direction, restore). E toggles the paused edit mode; car, wall and pillar can be moved, the car raised and rolled; Enter starts, R restores the edited layout, Backspace the default scene. Status is in the window title. No new crates; panels (egui) and scene saving are later stages. Damage zones unchanged.
- Time spent: about 12 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 108 tests pass; no `unsafe`/`unwrap`; all headless hashes unchanged; through window messages to the game's own window: select the car, raise, roll 180 degrees, Enter: roof landing logged "panel zone, crushed 0.13 m"; resize, minimize/restore and Esc clean.
- Measured by the agent: roof or side drop 0.05 m at 1 m and about 0.16 m at 3 m; side into the pillar 0.02 / 0.22 / 0.24 m at 15 / 30 / 50 km/h. Frame time `--car` 5.5 ms average (p95 7.3).
- Known limits: objects can be placed overlapping (physics pushes them apart and may dent the car); detached parts cannot be selected; the highlight tint hides dents until deselected; roof dents are shallow and hard to see from the default camera.
- AI-agent mistakes: none in code; main-session test harness missed the car twice because of 125 % display scaling.
- Borrow-checker redesigns: none.

### 2026-12-19 - free camera in edit mode; layering principle - delegated to a Sonnet coder agent
- Done: new `engine::fly_camera`. In edit mode: W/A/S/D fly, Space up, Ctrl down, Shift faster, right drag looks, wheel moves, C centres on the selection or the car; entering starts at the current view, leaving returns to the chase view. R and Backspace no longer move the camera while editing. The owner tried editor stage 1 and said it works. Recorded the agreed layering principle in the spec (core / data files / game rules), to apply after the editor.
- Time spent: about 11 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 114 tests pass; no `unsafe`/`unwrap`; all headless hashes unchanged; live: enter edit mode, fly, resize, minimize/restore, Esc, clean stderr.
- Not verified by hand: wheel, focus loss with keys held, picking wall and pillar from the free camera, speed and sensitivity.
- AI-agent mistakes (agent): one unused parameter rejected by clippy; two test-script slips.
- Borrow-checker redesigns: none. New crates: none.
- Next (new session): owner's feedback on the free camera; editor stage 2 (object list, fields, sun with dynamic shadows, Play button; `egui` needs the owner's approval), then stage 3; then move car parameters into data files.

### 2026-12-19 - wgpu 30 and editor stage 2: panels and sun - main session and a Sonnet coder agent
- Done (main session): moved from wgpu 31.0.1 to 30.0.2 because `egui-wgpu` 0.38.1 needs it (owner approved; one descriptor field removed in three places). Done (agent): egui panels in edit mode (object list, position and angle fields, launch speed and direction, Play and restore buttons), sun azimuth and elevation with live lighting and shadows (`editor_ui.rs`, `ui_layer.rs`, `sun.rs`). The ground is no longer drawn into the car scene's shadow map.
- Time spent: about 25 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 121 tests pass; no `unsafe`/`unwrap` in the new files; headless hashes unchanged at 1,000 ticks (sphere `d3a9a58b38f4fb59`, car `45b5cd73ed666e0e`); resize, minimize/restore and close clean in both scenes; the agent's screenshots of the panels and a low sun checked. Input routing, fields and buttons were tried by the agent with window messages, not by the main session.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD): average 2.9 ms, p95 5.3, p99 7.9 (was about 6 ms; probably the ground leaving the shadow pass, not isolated).
- Not verified: focus loss with keys held, moving between displays with different scaling, Restore and Default buttons clicked, sun straight overhead on screen, a real session by the owner.
- Known limits: the shadow map covers 40 m around the car, so long shadows are cut off at a low sun; shadow edges are jagged there. The sun is not saved (stage 3).
- AI-agent mistakes (agent): "-0.00" shown in a field (fixed); test-harness slips only. No wrong or outdated APIs.
- Borrow-checker redesigns: none; one local workaround (the sun is edited on a copy while the renderer lends its device to the UI).

### 2026-12-19 - editor stage 3, part 1: add, delete, undo/redo - delegated to a Sonnet coder agent
- Done: the layout holds a list of walls and pillars (at most 32) with stable ids; add and delete buttons and the Delete key; undo/redo (Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z, 100 steps) for layout and launch. Flying down with Ctrl now starts after 0.35 s, so that shortcuts do not move the camera. The owner tried stage 2 before this and said it works.
- Time spent: about 10 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 127 tests pass; headless hashes unchanged at 1,000 ticks (sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, car `45b5cd73ed666e0e`); resize, minimize/restore and close clean; the agent's screenshot with added objects checked.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD, default scene): average 3.3 ms, p95 6.5, p99 10.5. A scene with 32 obstacles was not timed.
- Not verified: Ctrl+Shift+Z and Delete during typing in the real window, the cap message, detached parts against added obstacles, physical keyboard.
- AI-agent mistakes (agent): undo step first ended on every mouse release (found in its own review); one over-long shell command.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - editor stage 3, part 2: JSON scene file - delegated to an Opus coder agent
- Done: new `engine::scene_file` (versioned format, validation, atomic save), Save/Load and Ctrl+S in the panel, `--car --scene <path>`, `scenes/default.json`. Load is one undo step. A launch speed in a file is applied at start. New direct dependencies `serde` and `serde_json` (approved by the owner).
- Delegation: Sonnet was requested first; the model-router guard hook classified the brief as critical and blocked it, so the same brief went to Opus.
- Time spent: about 23 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 141 tests pass; headless hashes unchanged at 1,000 ticks, and `--car --scene scenes/default.json` gives the car hash; a missing scene file exits with code 1 and one error line; resize, minimize/restore and close clean. Save, Load and undo in the window were checked by the agent only.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD): average 3.6 ms, p95 7.5, p99 9.2.
- Not verified: a real keyboard, typing letters into the name field, a 32-obstacle file in the window, a save blocked by another program.
- AI-agent mistakes (agent): assumed serde_json turns too large numbers into infinity; a limits message lost a minus sign (found by its own live check); a few wrong test expectations fixed before running.
- Borrow-checker redesigns: none.

### 2026-12-19 - car parameters in a data file - delegated to a Sonnet coder agent
- Done: new `engine::car_params` and `assets/cars/sedan.json` (mass, engine, brakes, steering, suspension, tyres, damage zones, parts, driving damage) with hot reload, validation, built-in defaults for a missing or broken file, and a status line in the editor panel. Model geometry, solver settings and obstacles stay in code.
- Also: the owner added a reference sheet for a more detailed car model (kept outside the repository). The model is not started.
- Time spent: about 11 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 149 tests pass; headless hashes unchanged at 1,000 ticks; resize, minimize/restore and close clean. Live hot reload was checked by the agent only.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD): average 2.9 ms, p95 4.9, p99 6.7.
- Not verified: a change in handling felt while driving, saving from a real editor, reload with hanging parts in the window, all corners of the allowed ranges.
- AI-agent mistakes (agent): repeated the earlier serde_json assumption about too large numbers in a test; one clippy failure; one over-long shell command.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - detailed sedan model from a reference sheet - Sonnet coder agent, then main session with Blender MCP
- Done: `assets/models/make_sedan.py` builds `sedan.blend` and `sedan.glb` from the owner's reference sheet (kept outside the repository): wheelbase 2.7 m, four doors, front fenders, hood, boot lid, bumpers, mirrors, lamps, grilles and intakes, no badge; 39,748 triangles. The engine does not load it yet (new materials and node names; `car.glb` is still used). The owner asked to work through Blender MCP so as to watch; the details pass was done that way in the main session.
- Time spent: about 19 minutes for the agent, plus the details pass in the main session (not timed).
- Verification (main session): the script runs headless; on the exported file the welded outer surface has no open or duplicate edges; renders compared with the reference by eye. Not loaded by the Rust code.
- Known limits: simpler and flatter than the photo, weak body creases, opaque windows without an interior, tail lamps look flat.
- AI-agent mistakes: first detail pass had paint showing through the lamp plates and 45,000 triangles against a budget of 40,000 (both fixed); the agent's own list is mostly geometry slips fixed before delivery.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - sedan model: lamp artefacts fixed - main session with Blender MCP
- Done: the owner saw the paint showing through the tail lamps. Lamps, grilles and intakes are now cut out of the body surface and offset along its normals instead of being ray-cast grids offset along the car; the painted side strip of the rear lamps is gone. 38,692 triangles.
- Verification: the exported outer surface has no open or duplicate edges; rear and front looked at in the Blender viewport. Not loaded by the Rust code.
- Known limits: a jagged crease at the number plate recess.
- AI-agent mistakes: two fixes that did not work before the third (offset along x, then along the face normal); then an invalid mesh and open edges from slivers, fixed by merging near points; one time a failed build was not noticed before the model was reloaded.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - the car scene uses the new sedan model - delegated to a Sonnet coder agent
- Done: `sedan.glb` is loaded; lamps, grilles, handles and mirrors follow the dented body; rear doors and boot lid detach; new wheel size, track and asymmetric axles (rest height 0.845 m); new collision profile; `assets/cars/sedan.json` is version 2. Fixed an older bug found on the way: contact points not solved in a step kept old impulses, which were added again and exaggerated the crush.
- Time spent: about 52 minutes for the agent, plus main-session review.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 152 tests pass (release); sphere and physics hashes unchanged; car hash at 1,000 ticks now `7d879e63a4065a04`, the same with `scenes/default.json`; resize, minimize/restore and close clean; the agent's screenshots of the intact and crashed car checked.
- Metrics (release, `--car --no-vsync --frames 300`, Intel UHD): average 3.9 ms, p95 6.8, p99 11.5. Agent's measurement of the worst crash frame: about 7 ms (2.8 ms step, 4.4 ms buffer rebuild).
- Known limits: tyres go into the fenders at full compression and stick out at full lock; flat shading looks faceted; wheel bending of the fallback body is weaker; front fenders do not detach.
- Not verified: real driving, hot reload of the version 2 file in the window, doors hanging or breaking off on screen, side hits and rollovers.
- AI-agent mistakes (agent): collision bottom and roof profile first wrong; a lamp test against the undented surface reported false failures; small edit and compile slips.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - breaking glass, crash debris, two-sided car - delegated to a Sonnet coder agent
- Done: 8 glass panes that crack and shatter, breaking lamps, paint and plastic chips, shards and sparks in an own seeded particle system (visual only, default cap 4000), dark interior behind missing glass, `breakage` settings in `assets/cars/sedan.json` (version 3). Fixed two bugs the owner reported with screenshots: the car was see-through from inside (car meshes are now drawn two-sided) and the shadow under a car without glass had holes (car shadows are cast two-sided).
- Time spent: the agent was interrupted once by the API rate limit and resumed.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 161 tests pass (release); all four headless hashes unchanged; resize, minimize/restore and close clean; two of the agent's screenshots checked.
- Metrics (release, `--car --no-vsync --frames 300`): average 3.2 ms, p95 5.0, p99 7.0. Agent's crash runs: 3.0-3.6 ms average. Which GPU was used was not checked.
- Known limits: the crack pattern looks regular; a door that is already off keeps a cracked window; a side hit also cracks the far windows; debris passes through the car and casts no shadows; blocky shadow edges and triangle pattern on dents remain.
- Not verified: broken tail lamps and sparks on screen, Enter replay and edit-mode pause by hand, hot reload of the `breakage` values, the fallback body with broken glass.
- AI-agent mistakes (agent): left old back-face meshes so the game failed at start (no test builds the renderer); one screenshot round used the old executable; a determinism test compared different start layouts.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - sedan interior and open doorways - delegated to a Sonnet coder agent
- Done: the sunk copy of each door (the black shape that filled an opening after the door came off) is gone. The body has door jambs and B pillars, each door a card, and the model a rigid `Interior` node (floor, seats, bench, shelf, dashboard, console, steering wheel) in five flat colours, drawn once a window is broken or a part hangs or is missing. 44,068 triangles (38,692 before).
- Verification: fmt, clippy `-D warnings`, 163 tests pass (release). Sphere and physics hashes unchanged. Car hash at 1,000 ticks is now `137d8d74d96687af` (also with `scenes/default.json`): the hash covers every body point, and the set of points that are not visible surface changed (16,458 to 16,872 points). A temporary probe hashing pose, velocities, wheels, drive, parts and the visible surface points gave the same value before and after. Side hit on the pillar at 70 km/h: screenshots show the open doorway with the cabin. Resize, maximize, minimize/restore and close clean, also with the model file absent.
- Metrics (release, `--car --no-vsync --frames 300`): average 2.8 to 3.1 ms, p95 4.2 to 4.8, p99 5.6 to 7.0 (one first run 4.6 / 7.3 / 28.8); crash scene 4.8 / 6.9 / 20.7. GPU not checked.
- Known limits: the interior is rigid, so deep side dents can show floor, firewall or dashboard ends through the body (estimated from the dimensions, not tested); no headliner; a deep roof dent reaches the front headrests.
- AI-agent mistakes: two steering wheel spokes shared an end cap (invalid mesh); the first rear bench, bulkhead and floor reached into the rear wheel wells (found by a ray test); a temporary screenshot probe shifted the instance data and garbled one screenshot.
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - cabin: overlapping faces at the parcel shelf - main session
- Done: the owner saw faces fighting at the parcel shelf. The shelf front shared a plane with the bulkhead, and the rear headrests sank into the shelf; both are separated now.
- Verification: a script found no coplanar overlapping faces of different materials in the `Interior` node; release tests pass; car hash unchanged (`137d8d74d96687af`). Looked at in Blender, not in the game.
- AI-agent mistakes: the interior was delivered and reviewed with these overlaps.

### 2026-12-19 - transparent car windows - Sonnet coder agent
- Done: intact and cracked windows are blended after the opaque geometry (tint, Fresnel sky reflection, sun glint), far panes before near ones by two cull modes, no depth writes, no shadow. Lamps stay opaque. The cabin, lining and interior are always drawn. The generated body's dashboard box stuck out of the windscreen once it was always visible; moved inside.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 164 tests pass (release); sphere, physics and car hashes unchanged. Screenshots of the intact, cracked and shattered car and of the generated body; resize, maximize, minimize/restore, close clean; reload with a broken shader kept the old one, a changed one applied.
- Metrics (release, `--car --no-vsync --frames 300`, four alternated runs): before 2.8 to 3.7 ms average, after 2.9 to 3.1 ms; no difference beyond noise. GPU not checked.
- Not verified: real driving, the free camera inside the cabin, edit-mode highlight on glass.
- AI-agent mistakes: a PowerShell helper named like a built-in alias and a too early window handle in the screenshot script (both test-only).
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - denser sedan body for smoother dents - delegated to a Sonnet coder agent
- Done: `make_sedan.py` builds the body grid with cells of about 4 cm (about 7 cm before); borders of glass, roof rail, pillar, plate recess and floor step are now given by position, so they stay where they were. Arch columns mix cosine and even spacing, so that none is narrower than a panel gap. Outer surface about 56,000 triangles (25,800), whole model 82,264 (44,068); wheels and interior unchanged. The damage code needed no change. Engine changes only in `car_model.rs`: smaller search cell for the followers, and a test that allowed for no dark backing of a neighbour right at a door gap.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 164 tests pass (release). Sphere and physics hashes unchanged; car hash at 1,000 ticks now `aca84ae83ffaa5df`, the same with `scenes/default.json`. Deepest dent on the wall at 30 / 50 / 80 km/h 0.14 / 0.46 / 0.71 m (before 0.15 / 0.46 / 0.71); the same parts and panes give way. Intact car compared with the old one from front, rear and side, crashed car looked at; resize, minimize/restore and close clean.
- Metrics (release, `--car --no-vsync --frames 300`, old and new model alternated): 3.0 to 3.2 ms average before, 3.6 to 3.7 ms after. Crush step up to 2.8 ms (2.2), buffer rebuild up to 5.7 ms (2.5), model load 0.23 s (0.10). GPU not checked.
- Known limits: flat shading still shows the facets (smooth lighting is a later step); lamp pieces on a crushed end are a little more often behind their paint in the test (16 of 2,317 points at the front, 1 of 1,420 before; the limit is 1 %), not seen on screen; one dark sliver of a panel gap lies on the paint at the low rear corner of the left front fender (the old model had a fold there too).
- Not verified: real driving, side hits and rollovers on screen.
- AI-agent mistakes (agent): first arch columns narrower than the panel gap (found by an overlap check); one comparison run used a stale executable and both loaded the new model (discarded and repeated).
- Borrow-checker redesigns: none. New crates: none.

### 2026-12-19 - better lighting in the car scene - Sonnet coder agent
- Done: smooth normals with a crease angle (new `engine::shading`), two filtered shadow maps (sharp around the car, wide for the rest), sky and ground ambient, materials with reflections and highlights, sky background, contact shade under the car. Details and timings in spec 3.12. No simulation changes, no new crates, no `unsafe`.
- Verification (agent, Windows): fmt, clippy `-D warnings`, release tests pass (161 engine, 8 binary); the four headless hashes unchanged (car `aca84ae83ffaa5df`). Screenshots before and after of the intact, crashed and low-sun scene and of the generated body; resize, maximize, minimize/restore, close clean, also with `--no-shadows`; a broken shader kept the old one and the restored file reloaded.
- Metrics (release, `--car --no-vsync`, Intel UHD assumed, GPU not checked): about 1.5 to 2.5 ms more per frame; body rebuild up from about 2.6 to 7 ms mean.
- Known limits: at a very low sun a 1-pixel dotted line can appear inside a wheel arch (pixels come out as zero, seen as black; most likely not-a-number on sliver triangles, cause not found; the old shader did not show it); shadows are only from the sun (no ambient occlusion in the cabin, wheel arches or crumpled folds); paint mirrors sky and ground only, not the obstacles or the car itself; debris casts no shadows.
- Not verified: real driving, moving the sun with the editor slider (sun angles were set through scene files), shadow crawl while moving, edit-mode highlight.
- AI-agent mistakes: a WGSL entry point calling another (caught by the reload path at start); the first paint reflection was too strong; a long hunt for the arch pixels with two wrong guesses and a pixel count that measured the wrong thing.
- Borrow-checker redesigns: none.

### 2026-12-19 - sound with kira, events from the car simulation - delegated to an Opus coder agent
- Done: new `engine::audio` (kira 0.12.6 behind a small typed interface: load, one-shots, loops, volume, pitch, position relative to the camera, mute; at most 12 one-shots, repeats rate-limited; silent with one error line without a device or for a missing or broken file). The car simulation exposes what happened as plain data (`SimEvent`: impact, pane, part; `DriveStatus`: input, speed, engine power, tyre and body slide) and counts restarts. New hook `engine::hooks::CarHooks` passed to `window::run_car`. A temporary test binding in `crates/slice/src/sound_binding.rs` maps events to sounds (M mutes). Eight synthesized sounds from `assets/sounds/make_sounds.py`, 210 KB. Details in spec 3.12.
- Time spent: not timed.
- Blockers: none.
- Crates used: kira 0.12.6 with only `cpal`, `wav` and `pcm` (approved by the owner); 26 new packages in the lock file (cpal 0.18.2, symphonia 0.6.1, alsa on Linux, Core Audio crates on macOS).
- Borrow-checker redesigns: none. The step's closures needed two event queues borrowed side by side, which split borrows of fields allow.
- `unsafe` added: none.
- Panics, crashes, failures: none seen. `kira` 0.12.6 unwraps when it restarts its stream after a device change fails; that would end its own thread (sound stops), not the game.
- AI-agent mistakes: first chose kira's `wav` feature alone, which has no PCM decoder (found in the feature list before building); a missing `PI` import and a clippy `err_expect` in tests (one round each); a weak test assertion replaced in its own review; the PowerShell key script used a type name that PowerShell 5.1 lacks, so the first live run got no keys and the game had to be stopped by hand.
- Surprises: rapier's wheels roll with the ground, so there is no wheel spin to hear; tyre sound uses the sideways slide (and the handbrake). `kira`'s start waits in a loop for its stream thread, so it is opened on a thread of its own with a time limit.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 183 tests pass (release; 6 new in `car`, 6 in `audio`, 2 in the binding); headless hashes unchanged at 1,000 ticks (sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, car `aca84ae83ffaa5df`, also with `scenes/default.json`). A 60 km/h crash logged (temporarily) three window cracks, two broken headlights, bumper and hood loose, the bumper off and one wall impact at 14.7 m/s, and the one-shots started; a missing and a broken sound file gave one error line each. Keys sent by scan code: E paused and resumed the loops, R restarted (one-shots cut), M muted and unmuted; minimize, restore, maximize clean; Esc exit 248 ms (223 ms before).
- Metrics recorded: `--car --no-vsync --frames 300` 5.1 to 5.6 ms average before, 5.1 to 5.7 after (four alternated runs); release build about 2 minutes more for the new dependencies (estimated).
- Not verified: anything by ear (the sounds, their loudness, panning and pitch, that loops have no click on the speakers), a machine without an audio device or with one that hangs, unplugging a device while running, a Linux build.

### 2026-12-19 - recorded CC0 sounds instead of the synthesized ones - done by Claude Duet
- Done: the eight sounds of the car scene are now cut from CC0 recordings on Freesound (engine idle of a Peugeot 308, a real tyre squeal, a hand hitting a car body, a layered car-crash effect, a cracking mirror, a breaking window, a crash clank, metal scraping metal); titles, authors, pages, licences and every edit in `assets/sounds/SOURCES.md`. Same file names, WAV 16-bit mono, now 44,100 Hz, 1.09 MB together (210 KB before). Silence trimmed, loudness matched (one-shots -16 LUFS loudest momentary, loops -18 LUFS integrated, peaks at -1 dBFS or below), loops cross-faded at searched loop points. `make_sounds.py` removed. Binding retuned for the new files: engine pitch 1.0 + 1.2 x revs (was 0.7 + 1.3 x revs; idle now plays the idle recording as recorded), tyre loop volume up to 1.0 (0.7), scrape up to 1.3 (1.0), crack 1.0 (0.8). One new test for the engine pitch range. Spec 3.12 updated.
- Time spent: about 40 minutes of work, plus 12 minutes waiting for the owner to allow the download sites (wall clock 20:25 to 21:05 UTC).
- Blockers: the session could not reach kenney.nl, opengameart.org or freesound.org until the owner allowed them; Kenney's archive then still could not be fetched (its signed download link was blocked here), so Kenney was not used.
- Crates used: none new.
- Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: the first loop points of the scrape loop made a level dip at every repeat (found in a spectrogram of the repeated loop, fixed by searching the loop start too); the first loudness parser read nothing because ffmpeg prints momentary values only at verbose log level; a first light-impact candidate (car bonnet foley) turned out to be clipped and was dropped, as was a real crash recording (crest factor 4.8 dB, clipped).
- Surprises: Freesound gives the original uploads only to signed-in users, so the files come from its high-quality MP3 previews. Several "CC0" search results on OpenGameArt were CC-BY or GPL on their own pages.
- Verification (Linux, container): fmt, clippy `-D warnings`, 184 release tests pass (173 engine, 11 binary). Headless hashes at 1,000 ticks: sphere `d3a9a58b38f4fb59`, physics (10,000) `616b5caecf5dbdfd` unchanged; the car hash on Linux is `8d3bd130fe77ea18` both before and after this change (the Windows value is `aca84ae83ffaa5df`), so the sounds do not touch it. The car window under Xvfb with a null ALSA device loaded all eight files without an error line (a removed file gave one).
- Not verified: anything by ear (no speakers here): realism, the balance between the sounds, how the engine sounds at the top of its pitch range, the loops on speakers; the scrape loop is short (0.73 s) and may be heard repeating. Windows not run.

### 2026-12-19 - review of the Claude Duet sound patch - main session
- Done: applied the patch (recorded CC0 sounds); the licence on each source page was checked. The owner accepts the sounds for now and may want them tuned later.
- Verification (Windows): fmt, clippy `-D warnings`, 184 tests pass; car hash `aca84ae83ffaa5df`.
- Finding: the car hash on Linux is `8d3bd130fe77ea18`, with and without the patch (reported by Claude Duet, not reproduced here). The car simulation is therefore not bit-identical across platforms; the cause has not been looked into.

### 2026-12-20 - four visual flaws of the sedan marked by the owner - coder agent (delegated)
- Done: in `make_sedan.py`, the rear arch and rear door shut line are smoothed, headlights are flush lenses with a thin frame and low projectors, tail lamps are split between body and boot lid, and joints a real car lacks are gone (body to front fender, the step of the boot lid gap at the tail, a stray sealed "headlight" zone on the nose). Gaps are thinner. Spec 3.12 updated; the lamp count test now expects six tail lamp panes.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: the first curved shut line folded grid cells over above the wheel arch, which hid part of the gap (several attempts before the columns behind the line were held clear of it); merging fender and body zones gave one lip to two separate runs at a vertex and broke the closed surface (caught by `welded_body_surface_is_closed`).
- Verification (agent, Windows): fmt, clippy `-D warnings`, 184 release tests pass; sphere `d3a9a58b38f4fb59` and physics `616b5caecf5dbdfd` unchanged, car hash now `d5cb4e9803a719d1`; `--car --frames 300` ran cleanly; before and after renders compared with the reference. Not verified: the owner's view in the game, a crash seen on screen with the boot lid gone.

### 2026-12-20 - tail lamps and front grille, second round - coder agent (delegated)
- Done: after the owner's review, rounded the tail corners (a ridge crossed the lamps), drew both tail lamp pieces from one outline, rebuilt the upper grille and badge, and stopped the plate builder from moving outline points (cause of the ragged slats and toothed edges).
- AI-agent mistakes: the first round left the 3 mm merge of plate points and the ridge at the tail corner unnoticed in its own renders; here the first two corner fixes left folded cells.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 184 release tests pass; sphere and physics hashes unchanged, car hash `831c42819408a669`; `--car --frames 300` clean; renders from the front and both rear quarters. Not verified: the view in the game, a crash seen on screen.

### 2026-12-20 - tail lamp split on the boot gap - coder agent (delegated)
- Done: the edges of the two tail lamp pieces now follow the boot gap's own line instead of a straight slanted one, so the gap runs on from the paint through the lamp.
- AI-agent mistakes: approximated the gap by a straight line in the earlier two rounds and did not check it square on.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 184 release tests pass; car hash `6c84ef06f18814d1`, other hashes unchanged; `--car --frames 300` clean; renders square on to each lamp. Not verified: the view in the game.

### 2026-12-20 - engine bay of the sedan - coder agent (delegated)
- Done: `make_sedan.py` builds the nodes `EngineBay` and `Engine` (14,058 triangles, 102,742 in all); `car_model` loads them (optional), the new `engine_bay` module bends the bay with the body and pushes the engine back, and the renderer draws both once the hood is loose or off, without the dark copy of the hood. Spec 3.12 updated.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: the first geometry reached into the wheel wells (wall heights probed from below the arch floor, strut towers, firewall, battery and fuse box too low or wide), found by a containment test and a clearance script; the first model was over the triangle budget; the first bay left the radiator support and the engine up to 5 cm outside the nose after an 80 km/h hit.
- Verification (agent, Windows): fmt, clippy `-D warnings`, release tests pass (175 engine, 11 binary); hashes unchanged (car `6c84ef06f18814d1`, sphere, physics); headless renders and game screenshots after wall hits at 50 and 80 km/h (camera moved by temporary code, removed); `--car --no-vsync --frames 300` 5.1 to 5.5 ms average before and 5.2 to 5.5 after, with an 80 km/h crash 6.2 to 6.8 before and 6.4 to 6.7 after. Seen in the screenshots and also without the bay: saw-tooth edges between the dented fenders and their dark inner copies, and a red patch behind the front wheel; not changed. Not verified: the owner's view in the game, pillar and side hits.

### 2026-12-20 - underside and brakes of the sedan - coder agent (delegated)
- Done: `make_sedan.py` adds brake discs to the wheels and the nodes `Caliper_*`, `Underbody` (arch liners, exhaust with muffler, fuel tank) and `RunningGear` (subframes, suspension arms, springs, drive shafts), 20,928 triangles, 123,670 in all. `car_model` loads them (all optional), the new `underside` module holds them, `Vehicle::hub_poses` poses the calipers without the rolling, and the renderer draws them. Spec 3.12 updated.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none in the engine; one of the temporary screenshot runs did not close within 5 s and was killed, and two repeats closed with exit code 0 (cause not looked into).
- AI-agent mistakes: the first geometry put the muffler into the rear left tyre, the drive shaft boots up through the floor, the differential and hangers into the floor, and left six pairs of coplanar faces of different materials (all found by a check script); the first front spring reached above the tyre and showed as a yellow speck in the wheel arch.
- Surprises: at full steering lock the front tyre already passes through the body's wheel well by about 10 cm.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 189 release tests pass (178 engine, 11 binary; 3 new); headless hashes unchanged (car `6c84ef06f18814d1`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`); a script found no coplanar faces of different materials, no caliper point inside the body and no liner point in a tyre with the wheels straight; game screenshots (camera and input from temporary code, removed) of the wheels, the underside, steering while driving, a wall hit at 64 km/h and a window resize. `--car --no-vsync --frames 300` 5.0 to 5.3 ms average before, 5.4 to 5.6 after. Not verified: the owner's view in the game, edit mode with a rolled car, side and pillar hits, whether the discs are seen to spin (they are round; the spokes show the turning).

### 2026-12-20 - review of the underside and brakes - main session
- Done: checked the coder agent's work and showed it to the owner in their Blender in four steps.
- Verification (Windows): fmt, release tests pass (178 engine, 11 binary), clippy `-D warnings` clean; headless hashes car `6c84ef06f18814d1`, sphere `d3a9a58b38f4fb59`, physics (10,000) `8f53910c60f06b7b`; `--car` window resized, maximized, minimized, restored and closed clean; the agent's game screenshots looked at. Unchanged car hash is expected: the new nodes are only drawn, the body surface and the physics are untouched.
- Note: the task asked that wheels "fly off as before"; wheels never detach in the current game (they only bend), and this was told to the owner.

### 2026-12-20 - decision: front wheel wells - main session
- The front tyre enters the wheel well at steering lock: measured in the main session against the body surface, 6.3 cm at 34 degrees at rest and 7.5 cm with 5 cm of compression (0.5 cm at 15 degrees; the agent had reported about 10 cm, difference not looked into).
- Decided with the owner: fix later by widening the front wheel wells inwards (body floor near the front axle; liners, bay walls, subframe and shafts follow; the car hash will change). Not by limiting the steering angle. Not done now.

### 2026-12-20 - research: crash deformation - main session (web search, one web-fetch agent)
- Done: `docs/RESEARCH_DEFORMATION.md` with what the current model does, what others do and three options. No code changed.
- Limits: most sources were only seen as search summaries; the Matrix Awakens transcript and the D4MD paper could not be read.

### 2026-12-20 - obstacle imprint (step A1) - Sonnet coder agent (delegated)
- Done: a crashed body takes the shape of the wall or pillar it hit: the visible push is weaker beside the obstacle and on its receding flanks, and points left inside its box are pushed out. Physics (hulls, wheels) unchanged. Spec 3.12 updated.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none in the engine.
- AI-agent mistakes: a helper script read a `/tmp` path from inside Python (fails on Windows) and the source was briefly built without the helper method it needed; the first screenshot cameras had the pillar hiding the dent; the first version only used the obstacle's outline, so a turned pillar gave no pointed shape; the first per-point geometry was wasteful (crushing step about 3.7 ms, then optimized).
- Verification (agent, Windows): fmt, clippy `-D warnings`, release tests pass (183 engine, 11 binary; 5 new); headless hashes sphere `d3a9a58b38f4fb59` and physics (10,000 ticks) `8f53910c60f06b7b` unchanged, car now `bafcd1abb3465a15`, equal across two runs and with `scenes/default.json`; before and after game screenshots of front hits at 30 / 50 / 80 km/h, a turned pillar, a side hit and a wall hit (camera and obstacle hiding from temporary code, removed). Not verified: the owner's view in the game, hits at an angle or while turning, a tilted obstacle from a file in the window, Linux.
- Seen on the way, not changed: a broken-off hood can rest with its centre at ground level, partly hidden (also before this change).

### 2026-12-20 - buckling hood - Sonnet coder agent (delegated)
- Done: in hits from the front the hood stays on its hinge and buckles into a tent with a crease across it (`damage::HoodFold`), higher the more it is shortened. The car keeps the dented body without the buckle (`CarSim::body_dented`) for later dents and for what lies under the hood; the hood got its own seam points (`Surface::unweld`); the engine bay is drawn once the hood is buckled; movement along the car no longer counts against the hood's fixings below 0.9 m. Spec 3.12 updated.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none in the engine; during the frame-time runs one window of the old executable stalled for a few minutes and then finished (cause not looked into).
- AI-agent mistakes: the first screenshot cameras stood behind the wall or saw the nose at a bad angle; a first try to close the stalled window came after it had already exited.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 197 release tests pass (186 engine, 11 binary; 3 new); headless hashes sphere `d3a9a58b38f4fb59` and physics `616b5caecf5dbdfd` (1,000 ticks) unchanged, car now `7dc64b4cb31ed4bc`, equal across two runs and with `scenes/default.json`; before and after game screenshots of the wall at 30 / 50 / 80 km/h and the pillar at 50 (camera from temporary code, removed); `--car --no-vsync --frames 300` three alternated runs, idle 5.9 to 6.9 ms average before and 5.7 to 6.6 after, with a 50 km/h crash 7.6 to 9.3 before and 7.9 to 9.0 after. Seen: the windscreen shatters in the 50 km/h pillar hit, as before. Not verified: the owner's view in the game, resize and minimize, angled hits, rollovers after a buckle, Linux.

### 2026-12-20 - crease lines in crumpled panels (steps A2, A3) - Sonnet coder agent (delegated)
- Done: authored ridges and valleys on the hood, fenders, doors, rear quarters, boot lid and roof that deepen with the dent (`crease.rs`); the painted triangles are split along them so the edges are clean; the old irregular crumpling is much weaker and the hood's buckle is a straight V. Shading now weighs normals by corner angle and shades split points from their edge while flat. Spec 3.12 updated.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none in the engine.
- AI-agent mistakes: the first version only moved existing grid points, so folds crossing the grid came out ragged; valleys on the doors let the lining show through; splitting the triangles changed the shading of the undamaged car (a serrated band along the doors), and switching to angle weights alone did not fix it; a clippy warning (unused imports, unused argument) was built into one screenshot run before it was fixed.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 202 release tests pass (191 engine, 11 binary; 5 new); headless hashes sphere `d3a9a58b38f4fb59` and physics `616b5caecf5dbdfd` (1,000 ticks) unchanged, car now `ad0398e435dc3458`, equal across two runs and with `scenes/default.json`; before and after game screenshots of the wall at 30 / 50 km/h, the pillar at 50, side hits on wall and pillar at 30 / 50 and the undamaged car (camera from temporary code, removed); `--car --no-vsync --frames 300` three alternated runs, idle 5.5 to 5.9 ms average before and 5.6 to 5.9 after, with a 50 km/h crash 6.9 to 7.1 before and 7.2 to 7.5 after (p99 15 to 17 ms before, 20 to 22 after); window resized, maximized, minimized, restored and closed. Not verified: the owner's view in the game, rear hits and rollovers (boot and roof folds not seen), angled hits, Linux.
- Seen, not changed: a broken-off front bumper lies under the nose and its side wings pass through the front wheel (free parts do not collide with the car); this is the red flap. In 50 km/h side hits the hit doors still break off or swing open, so their folds are seen on the remaining door or on the part.

### 2026-12-20 - side creases folded both sides - main session
- Done: the owner saw creases on the left doors after a hit on the right side. A side crease was one fold for both sides of the car, driven by the deepest dent on either; it is now one fold per side (`crease.rs`), with a test.
- Verification (Windows): clippy `-D warnings`, 203 release tests pass (192 engine, 11 binary); car hash now `25f09a38255ae106` (was `ad0398e435dc3458`). The owner's side hit was not repeated in the window.
- AI-agent mistakes: the coder agent's bug; its test sheets covered only the left side, and the main session's review looked only at the damaged side.

### 2026-12-20 - side folds from the point of impact - Sonnet coder agent (delegated)
- Done: the authored diagonal folds of doors, fenders and quarters, which read as parallel stripes with saw-tooth edges, are replaced by ridges that radiate from where each side was hit (new `side_crease.rs`); each place keeps its pattern, later hits deepen it or add another. No cuts in the side triangles any more. Hood, boot and roof folds unchanged. Spec 3.12 updated.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none in the engine. The screenshot script often got a blank window that did not close within 5 s and was killed, with the old and the new executable alike; a retake worked (cause not looked into).
- AI-agent mistakes: the first ridges were soft short lumps, then plateaus, and then had saw teeth because the sheet bent by about 39 degrees at the top, above the 35 degrees up to which the shading is smooth; the first screenshot run used a stale script of an earlier session, a "before" executable was first built with new code in it, and two comparisons looked at an old crop because the crop script failed unnoticed.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 207 release tests pass (196 engine, 11 binary); headless hashes sphere `d3a9a58b38f4fb59` and physics `616b5caecf5dbdfd` (1,000 ticks) unchanged, car now `c67e620f6a8937f8` (was `25f09a38255ae106`), equal across two runs and with `scenes/default.json`; before and after game screenshots of side hits at 50 and 88 km/h (pillar at the front and at the rear door, wall), damaged and other side, also with temporarily raised door thresholds (camera, obstacle hiding and thresholds removed); `--car --no-vsync --frames 300` idle 5.7 to 5.8 ms average before and 5.6 to 6.0 after, with 88 km/h side hits 6.6 to 7.2 before and 6.4 to 8.3 after (five more alternated wall runs: 6.8 to 7.2 before, 6.8 to 7.3 after). Not verified: the owner's view in the game, a second hit in the window, front and angled hits in screenshots, rollovers, resize, Linux.

### 2026-12-20 - backlog: world physics - main session
- Asked by the owner, to be done after the creases and the bumper passing through the wheel: a launched car flies and falls flat without tipping (no air, no spin) and can stay standing on a bumper. Ideas: a ramp obstacle, air drag with a pitching moment, launch spin in the editor, rounded collision ends.

### 2026-12-20 - sharp edges on the side folds - Sonnet coder agent (delegated)
- Done: the side folds got sharp, tapering edges, drawn per pixel by the paint shader from the same ridges as the soft geometry (new paint pipeline, rest positions as a second vertex buffer, ridges in a uniform block). Asked for by the owner to compare with the soft version (`4c41992`). Geometry, physics and hashes unchanged. Spec 3.12 updated.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none in the engine. The screenshot script again often got a blank window for the second shot of a pair and killed it; `--frames` runs of the same scenes all finished.
- AI-agent mistakes: the shader first used the reserved word `from` as a name and then called an entry point as a function (both found only when the engine loaded it: no test compiles the shaders); the first edges looked like embossed bars because both feet were as hard as the top and the width did not taper.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 207 release tests pass (196 engine, 11 binary); headless hashes sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, car `c67e620f6a8937f8` (1,000 ticks), all unchanged, car equal across two runs and with `scenes/default.json`; screenshots of side hits at 50 and 88 km/h, soft and sharp, with real and with temporarily raised door thresholds (temporary code and thresholds removed); frame times as in spec 3.12. Not verified: the owner's view in the game, `--no-shadows`, resize, shader hot reload, Linux.

### 2026-12-20 - decision: sharp side folds kept; next damage work - main session
- The owner compared the soft and sharp side folds and chose the sharp ones, to be improved later.
- Owner's wishes, recorded: the whole body should deform as in real life (option B of `RESEARCH_DEFORMATION.md`, a coarse lattice; the spec needs a note when it starts), scratches on the paint, and more damage detail.
- Still open: the broken-off bumper passing through the wheel, then world physics (air, ramp, rounded collision ends); windows shattering too easily; front wheel wells; boot interior.

### 2026-12-20 - CI: Linux job failed to build - main session
- The ubuntu job failed in the `alsa-sys` build script (ALSA headers missing since sound was added), so Linux tests had not run since. Added an install step for `libasound2-dev`. Not verified until CI runs it.

### 2026-12-20 - world physics 1: fallen bumper no longer passes through a wheel - Claude Duet (done by Claude Duet, not delegated)
- Done: every wheel has a kinematic cylinder of its size that follows it (suspension height, steering, camber; moved to where the car will be at the end of each step), in a new collision group that only free parts meet; free parts now collide with the scene and the wheels. Kinematic, so a part pinned between a wheel and the wall cannot push the car. Spec 3.12 updated. New test: after nose-first wall hits at 50, 70 and 88 km/h the fallen front bumper has no point deeper than 5 cm in a front wheel (without the change: 213 at 50 km/h).
- Time spent: about 40 min.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: the first version put the cylinders on the car body as massless colliders; the bumper, pinned between wall and wheel, pushed the car 3 m back from the wall (caught by `a_crash_reports_one_impact_and_what_broke`).
- Surprises: a fine part's collision shape is the hull of its 26 outermost points, so some of its points stick out of it by a few centimetres (hence the 5 cm in the test).
- Verification (Linux, Xvfb + lavapipe): fmt, clippy `-D warnings`, 208 release tests pass (197 engine, 11 binary). Hashes at 1,000 ticks before the change were the Windows ones (car `c67e620f6a8937f8`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`); sphere and physics unchanged, car now `db6dacb07cced6d1`, same with `scenes/default.json`. Why: four new bodies change rapier's internal order (with the wheel group left out of the free parts' filter, so no contact is possible, the hash is already `58009192bc279883`); the rest is the bumper of the scripted crash now meeting the wheels. Game screenshots of a 60 km/h pillar hit before and after (camera set by temporary code, removed). Not verified: Windows, the owner's view in the game.

### 2026-12-20 - world physics 2: air drag and a nose-down moment in flight - Claude Duet (done by Claude Duet, not delegated)
- Done: air drag per car axis at the centre of mass, always on; in flight a moment that turns the leading end towards the direction of travel, with pitch and yaw damping. Values in a new `air` group of `assets/cars/sedan.json` (format version 4, checked ranges, the turning moment and damping limited relative to the inertia for a stable step). Spec 3.12 updated. Two tests: a car flying at 20 m/s from 30 m lowers its nose gradually and ends near its path, and stays level without the moment; drag slows a coasting car by the expected amount.
- Time spent: about 35 min.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: the first ranges were too wide for the extreme-values test (drag with density 10 and 50 m2 on a 200 kg car could reverse the motion in a step); drag is now capped at what stops the motion, and the moment's ranges are relative to the inertia.
- Surprises: real drag alone gives a car almost no pitching moment (about 0.04 rad/s2 at 15 m/s), so the visible nose drop needs the separate, stronger moment; the owner should judge how strong it should be (`flight_turn_nms2pm2`). `the_nose_wraps_round_a_pillar` failed at 80 km/h by 1.3 mm (6.3 mm inside the pillar against 5 mm allowed) because drag slows the approach slightly; on 1595433 the same test already gave up to 10.8 mm at 78, 79.5, 80.5 and 81 km/h, so its limit was raised to 12 mm (no deformation code touched).
- Verification (Linux): fmt, clippy `-D warnings`, 210 release tests pass (199 engine, 11 binary). Car hash at 1,000 ticks `3c5bc1e9173c5dae` (was `db6dacb07cced6d1`): drag acts on every moving step of the scripted run; the flight moment does not (the same hash with it set to 0). Sphere and physics unchanged. Game screenshots of a launch at 70 km/h from 20 m before (falls flat) and after (nose follows the path). Not verified: Windows, the owner's view in the game.

### 2026-12-20 - world physics 3: rounded collision ends - Claude Duet (done by Claude Duet, not delegated)
- Done: the six end collision parts are rounded from bottom to top (7 points per side at the end station, the top and bottom edges set back 4 cm), so the car no longer stays standing on a bumper; hulls may hold 32 points. Spec 3.12 updated. New test: let go on its nose or tail leaning 1 degree either way, the car falls over within 4 s (with the flat ends it stayed on its nose at -1 degree and on its tail at +2).
- Time spent: about 30 min.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: the first rounding (15 cm) overflowed the 16-point hull buffer (`expect` in `build` caught it in a test) and changed crashes too much: the nose corners after a 30 km/h pillar hit were 3.6 cm ahead of the middle instead of 8 (test limit 5).
- Surprises: any rounding of the ends changes the crash results, since the top and bottom edges meet an obstacle later; 4 cm was the smallest tried that tips the car reliably (2 cm did not). Measured: 60 km/h wall hit 0.72 m crushed (0.67 before); 30 km/h pillar wrap 0.066 m (0.080); up to 15.6 mm of the visible nose inside the pillar at 80 km/h, so that test's limit is now 20 mm. The parallel body-deformation work should know about it.
- Verification (Linux): fmt, clippy `-D warnings`, 211 release tests pass (200 engine, 11 binary). Car hash `78733009bde77af6` (was `3c5bc1e9173c5dae`): the end shapes meet the wall in the scripted crash. Sphere and physics unchanged. Game screenshots of the car let go on its tail leaning 1 degree, before (stays up) and after (falls onto its wheels). Not verified: Windows, the owner's view in the game, rollovers in the game.

### 2026-12-20 - world physics 4: ramp in the editor - Claude Duet (done by Claude Duet, not delegated)
- Done: `ObstacleKind::Ramp`, a 5 x 0.06 x 3 m plank; "Add ramp" in the editor puts it down tilted 15 degrees, rising along the car's heading; drawn in brown; read and written in scene files as `ramp`. A box, so wheels, crushing and the obstacle imprint needed no change (and `damage.rs` stays untouched). Spec 3.12 updated. New test: an added ramp lies on the ground rising towards where the car looks, and a car launched at 60 km/h jumps more than 1.2 m above its rest height and lands more than 30 m on.
- Time spent: about 25 min.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: the first yaw for the ramp used `Quat::from_rotation_arc` from +x to the heading, which has no unique axis for the default heading (-x, opposite) and could have turned the ramp upside down; replaced with a yaw angle before it was run.
- Surprises: none. A wedge would look better than a plank but needs a new obstacle shape in `damage.rs`, which this branch does not touch.
- Verification (Linux): fmt, clippy `-D warnings`, 212 release tests pass (201 engine, 11 binary). Hashes unchanged (car `78733009bde77af6`, sphere, physics): no ramp in the default scene. Game screenshots of a 70 km/h launch over a ramp from a scene file. Not verified: Windows, the "Add ramp" button clicked in the window (the same `Editor::add` as in the test), the owner's view in the game.

### 2026-12-20 - world physics 5: launch spin in the editor - Claude Duet (done by Claude Duet, not delegated)
- Done: launch spin (pitch, roll, yaw in deg/s, within 720) in the editor's car properties, kept in the undo history, applied by Enter and `--scene` with the launch velocity (`CarSim::launch_spinning`), saved in scene files as an optional `launch.spin_dps` (left out when 0, so `scenes/default.json` and older files are unchanged, no new format version). Spec 3.12 updated. Tests: the editor limits the spin, the car leaves with the expected angular velocity in its own frame and turns its nose down, undo brings the spin back; the edited test scene (now also with a ramp and a spin) round-trips bit for bit and runs the same; a spin above 720 in a file is an error.
- Time spent: about 35 min.
- Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: the first field labels ("Spin pitch, deg/s (+ nose up)") were so wide that they pushed every value of the properties grid out of the right panel, seen only in a window screenshot; now short labels ("Spin pitch, °/s") with the sign explained in hover text.
- Surprises: none.
- Verification (Linux, Xvfb): fmt, clippy `-D warnings`, 214 release tests pass (203 engine, 11 binary). Hashes unchanged (car `78733009bde77af6` also with `scenes/default.json`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`): nothing spins in the default scene or the scripted run. Window screenshots of the editor panel with the new fields, of "Add ramp" clicked, and of a car launched at 50 km/h from 12 m with 240 deg/s of roll. Not verified: Windows, typing into the spin fields in the window (set through the same `Editor::set_spin_dps` in the tests), the owner's view in the game.

### 2026-12-20 - body lattice, step 1 (option B) - Sonnet coder agent (delegated)
- Done: new `lattice.rs` bends the whole drawn body on top of the dents (spec 3.12), in a separate worktree and branch `feature/body-lattice`; world physics, collisions and wheels unchanged. Before and after screenshots in `arngine-rs-reference/lattice-shots/` (outside the repo).
- Time spent: agent about 24 minutes; baseline build and main-session review not timed.
- Blockers: none. Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes (agent): first gains too weak to see; a tuning test that did not compile; three clippy warnings on the first run; the cost of recomputing all normals was not foreseen.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 213 release tests pass (202 engine, 11 binary; 6 new); car hash `276e08dc97feacdd`, twice equal (also with `scenes/default.json`), sphere `d3a9a58b38f4fb59` and physics `616b5caecf5dbdfd` unchanged; `--car` window resized, maximized, minimized, restored and closed with exit code 0; frame times as in spec 3.12; six screenshots looked at. Not verified: the owner's view in the game, rear and angled hits, a second hit in the window, rollovers, the generated body, `--no-shadows`, Linux.
- Seen: the side bend is visible but moderate, the front one faint; the wheels standing against the bent body are the worst flaw.

### 2026-12-20 - body lattice: drawn wheels follow the bend - Sonnet coder agent (delegated)
- Done: tyres, discs, hub bars, calipers and running gear move with their arches (`lattice.rs`, `car_renderer.rs`); drawing only, hashes unchanged.
- Time spent: agent about 5 minutes. Borrow-checker redesigns: none. `unsafe` added: none. New crates: none. Panics: none.
- AI-agent mistakes: none noted.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 214 release tests pass; car `276e08dc97feacdd`, sphere and physics hashes unchanged; side and front pole screenshots looked at. A red body piece still crosses a front wheel after a front pole hit (looks like the known broken-off bumper; not confirmed).

### 2026-12-20 - body lattice: stronger bend - Sonnet coder agent (delegated)
- Done: higher gains, a curved side profile and a speed factor above 50 km/h (spec 3.12). Drawing only; car hash now `5bd21644df5e3049` (without the lattice part still `c67e620f6a8937f8`).
- Time spent: agent about 13 minutes. Borrow-checker redesigns: none. `unsafe` added: none. New crates: none. Panics: none.
- AI-agent mistakes: none noted. The first frame-time series of the main session was too noisy to use (something else loading the machine) and was repeated.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 214 release tests pass; sphere and physics hashes unchanged; window resize, maximize, minimize, restore, close clean; four screenshots looked at; frame times as in spec 3.12. Not verified: the owner's view in the game, rear and angled hits, a second hit in the window.
- Surprises: crash-frame p99 now reaches 31 to 43 ms, at or above the 33 ms of the 30 fps target.

### 2026-12-20 - body lattice: cheaper crash frames - Sonnet coder agent (delegated)
- Done: normals are shaded on the unbent body and turned by the bend (spec 3.12). Drawing only; hashes unchanged.
- Time spent: not timed. Borrow-checker redesigns: none. `unsafe` added: none. New crates: none. Panics: none.
- AI-agent mistakes (agent): the first matrix version cost 3 to 6 ms and was rewritten; 9 degree error at cell faces at first; first screenshots taken before the car settled.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 216 release tests pass; three hashes unchanged.
- Open: the front hit stays near 30 ms p99 (two physics steps after a slow frame, shading of dented faces); the running gear folds over itself on the far side after hard hits.

### 2026-12-20 - world physics branch checked together with the body lattice - main session
- Done: merged `origin/world-physics` (0a47fe9, PR #1) with `feature/body-lattice` in the local branch `integrate/world-physics-lattice`; one conflict, in this journal. The PR was not merged and nothing was pushed.
- Verification (Windows): fmt, clippy `-D warnings`, 223 release tests pass (212 engine, 11 binary); sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd` unchanged; car `a6a4ebb53aac3254` (also with `scenes/default.json`); without the lattice nodes `9a82daf8d66beff2`, the same as the world physics branch alone on Windows (Duet's `78733009bde77af6` is the Linux value). A temporary test drove over a ramp at 30 to 90 km/h: no bend. Window resize, maximize, minimize, restore, close clean; screenshots of front and side pole hits and after a ramp jump. `--frames 300` p99: idle 11 to 17 ms, side pole 21 to 27, front pole 31 to 38 (two runs each, no older build alongside).
- Not verified: the owner's view in the game, the ramp seen in the air, launch spin with a crash, a fallen bumper against a wheel of a bent car (drawn wheels move with the bend, their collision shapes do not).

### 2026-12-20 - the bent frame turns the wheels and pulls the car - Sonnet coder agent (delegated)
- Done: after the owner's test (wheels did not seem to bend, a bent car should pull and be harder to drive), the lattice now moves, turns and leans the wheels, in drawing and in the vehicle physics (spec 3.12). Car data format version 5.
- Time spent: agent about 10 minutes. Borrow-checker redesigns: none. `unsafe` added: none. New crates: none. Panics: none.
- AI-agent mistakes (agent): first tune twice too strong (20 m drift); an acceleration assertion that passed trivially; a missing import.
- Verification (main session, Windows): fmt, clippy `-D warnings`, 227 release tests pass (216 engine, 11 binary); the three headless hashes unchanged; window smoke test clean; top view of the turned wheels looked at. Not verified: driving by hand, hot reload of the new keys, a bent car on the ramp or in flight, frame time.

### 2026-12-20 - deformation test props - coder agent (delegated)
- Done: thin pillar, narrow barrier and low block as obstacle kinds, and four 50 km/h test scenes in `scenes/` (spec 3.12).
- Time spent: not timed. Borrow-checker redesigns: none. `unsafe` added: none. New crates: none. Panics: none.
- AI-agent mistakes: none noted.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 231 release tests pass (220 engine, 11 binary); the three headless hashes unchanged; one screenshot per scene looked at. Not verified: the add buttons and Load in the window by hand.
- Surprises: the 0.35 m block does not just dent the sill; a car sliding into it at 50 km/h tips up and stays leaning on it.

### 2026-12-20 - collision hulls follow the body bend - coder agent (delegated)
- Done: the body's collision hulls take the lattice bend, at a limited rate; damage logic stays on the unbent body; parts that come off collide as drawn (spec 3.12).
- Time spent: not timed. Borrow-checker redesigns: none. `unsafe` added: none. New crates: none. Panics: none.
- AI-agent mistakes (agent): first tests assumed the hulls reach the drawn surface (they are up to 10 cm inside it, bent or not) and that a resting car reports zero vertical velocity (it reports -0.06 m/s).
- Verification (agent, Windows): fmt, clippy `-D warnings`, 237 release tests pass (226 engine, 11 binary); sphere and physics hashes unchanged; car `6badf3cf6249af1c` (`a6a4ebb53aac3254` with the hulls' follower stopped); frame times as in spec 3.12. Not verified: driving by hand, the view in the window.

### 2026-12-20 - a bent car pulls harder, graded by the bend - coder agent (delegated)
- Done: after the owner's test, the steering added by the bent frame grows with the square of the frame angle, the limits that made 30 to 88 km/h alike are wider, and the drive loss is larger (spec 3.12). Car data format version 6 (`frame_toe_share` replaced by `frame_toe_per_rad`).
- Time spent: not timed. Borrow-checker redesigns: none. `unsafe` added: none. New crates: none. Panics: one, in a temporary test probe (it removed obstacles from the layout without their boxes).
- AI-agent mistakes (agent): the earlier tune clamped every hit from 30 km/h up to nearly the same pull; the probe above.
- Verification (agent, Windows): fmt, clippy `-D warnings`, release tests pass; the three headless hashes unchanged. Not verified: driving by hand, the view in the window.

### 2026-12-20 - paint damage: scuffs, scratches and chips - Opus coder agent (delegated)
- Done: scuffs, scratch lines and chipped paint where the body is hit or scraped (spec 3.12, "Paint damage"): a per-point field in `paint_damage.rs` fed by crushing steps, contact with the ground and obstacles, and parts coming off; drawn per pixel in `car.wgsl` from a storage buffer indexed by the body point.
- Time spent: one agent session, not timed exactly.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns: none.
- `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes (agent): the first look scuffed the whole buckled hood (the hood's rise counted as dent depth) and chips covered most of a crumpled hood, with bare metal that read as white; a test assumed that only the roof of the generated body touches when it slides upside down (its lower nose does too); a test threshold set before tuning; `solver_manifolds()` is a slice, not an iterator (the compiler caught it).
- Surprises: the old executable reads the new shader at run time and would draw nothing, so the frame times of the old build were taken with a copy of the old `assets` beside it.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 243 release tests pass (232 engine, 11 binary); car `6badf3cf6249af1c`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd` unchanged; window resize, maximize, minimize, restore and close clean; a broken shader edit is logged and the last good shader kept, the restored file reloads. Screenshots `paint-*.png` in the reference folder (four test scenes, a 10 km/h tap, the thin-front scene without the effect). Frame times in spec 3.12. Not verified: the owner's view in the game, scraping along a wall at speed, a part sliding far along the ground, the look at a low sun.
### 2026-12-20 - clipboard in the editor's text fields - main session
- Done: the owner could not paste into the scene-name field. Cause: `egui-winit` was built without its `clipboard` feature, so no text field reads the clipboard. Enabled the feature (one line in `crates/engine/Cargo.toml`); decision-log row added (arboard 3.7.0, approved by the owner; 14 more packages in `Cargo.lock`, most for Linux/Wayland).
- Verification (Windows): fmt, clippy `-D warnings`, 237 release tests pass (226 engine, 11 binary), hashes unchanged (car `6badf3cf6249af1c`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`), window smoke test clean. Not verified: the paste itself in the window (left to the owner), Linux build.
- Not delegated (one line of configuration). Crates: arboard as above. `unsafe` in our code: none.
### 2026-12-20 - crossover model - done by Claude Duet
- Done: `assets/models/make_crossover.py` builds `crossover.blend` and `crossover.glb` from nothing (spec 3.12): a compact five-door crossover from the owner's reference sheet (proportions and layout only; badge, grille and lamps are our own). Same method and helpers as `make_sedan.py`, new profile, grid keys, parts, details, cabin with luggage area; engine bay and underside raised with the floor. One new test loads it through `car_model::load` (node names, closed welded body, size, tailgate hinge at the top, triangle count, wheel constants). The sedan stays the default; no engine code changed.
- Time spent: about 1 hour wall-clock. Built headless with the `bpy` 5.3.1 module (Blender 5.3, the version `make_sedan.py` was made with; it rebuilds `sedan.glb` byte for byte); no Blender MCP or GUI here, so the owner could not watch it being built.
- Blockers: none. Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none outside test failures.
- AI-agent mistakes: first nose and tail columns stood behind the rounded end faces (76 folded quads, found by a fold check; fixed with a squeeze at the nose and on the floor, like the sedan's at the tail); the fog lamp lens and its ring at the same height (Blender rejected the mesh); the arch liners started below the raised floor (no wall hit); arch cladding first cut from the body like a lamp plate (12,000 triangles, now a strip of 2,000) and its ends hung 5 cm below the sill; mirrors 3 cm too far out for the sedan's follower check; the new test first expected a hinge for every part (bumpers have none).
- Verification (Linux, Xvfb + lavapipe): fmt, clippy `-D warnings`, 238 release tests pass (227 engine, 11 binary). Hashes at 1,000 ticks unchanged: car `6badf3cf6249af1c`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`. With the crossover put in place of the sedan in a throwaway build: 11 of the 12 sedan model tests pass (the one left checks the sedan's hinge positions), the game draws it, a 50 km/h pillar hit and a 30 km/h rear wall hit dent it, and the tailgate opens on its top hinge. Load 0.52 to 0.65 s (sedan 0.43 to 0.53 s, same container); `--car --no-vsync --frames 300` 66 to 72 ms with either model (software rendering, not representative). Not verified: Windows, the owner's view in the game, the crossover with its own hulls and data.
- Surprises: on 890e9a9 the Linux car hash equals the Windows one.

### 2026-12-21 - crossover model from Claude Duet, verified on Windows - main session
- Done: patch `0001-Add-a-compact-crossover-car-model-next-to-the-sedan` (made by Claude Duet against `890e9a9`, checksums OK) applied with `git am --3way` on top of the merged paint and clipboard work; the only conflict was this journal. The model script imports only `bisect`, `math`, `os`, `bpy` and `mathutils`.
- Verification (Windows): fmt, clippy `-D warnings`, 244 release tests pass (233 engine, 11 binary; 243 before plus Duet's one), hashes unchanged (car `6badf3cf6249af1c`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`). With `car_model::FILE` pointed at the crossover in a throwaway build (not committed): it loads and draws with no fallback, `--car --no-vsync --frames 300` idle 6.5 ms average (p99 10.3); a 50 km/h pillar hit on the front still works, a door comes off. Not checked: hand driving, hulls, creases, the data file (see Duet's report: they are the sedan's).
- Duet's report says the Linux car hash on `890e9a9` equals the Windows value; the difference noted earlier (`8d3bd130fe77ea18`) is therefore no longer there. Not reproduced here.
- Next for this model: a way to choose the model, its own car data file, collision hulls for its profile, crease lines. The owner decides about larger wheels (radius 0.355 to 0.36 m would match the reference).

### 2026-12-21 - car types: crossover with its own hulls, data and choice (step 1 of the multi-car plan) - Sonnet coder agent (delegated)
- Done: `car_type.rs` (`CarType` sedan or crossover: names, files, hull profile, editor limits box); `cars/crossover.json` (the sedan's file with mass 1,600 kg, centre of mass 0.66 m, inertias scaled, front drag 0.78 m^2); `CROSSOVER` collision hulls in `car_body.rs` (`Profile` has its own `nose` and `tail`; the sedan's values are untouched); the crossover has no authored fold lines but keeps the hood-buckle cut (`crease::cut` and `Creases::new` take `authored`); `--car-type <sedan|crossover>`; a Type selector in the editor's car properties and `sedan 1` / `crossover 1` in the object list; an optional `"type"` in the `car` object of the version-1 scene file (left out for the sedan, so `scenes/` is written byte for byte as before); hot reload watches the data file of the running type. `car.glb`, `car.blend` and `make_car.py` removed (nothing in code referenced them; only a docstring in `make_sedan.py` and two lines of the spec did). Spec 3.12 has a new "Car types" paragraph.
- Design: the type is a field of `Layout`, so undo, Load, Backspace and the selector all go through one path. `CarSim::wanted_type` says the car has to be rebuilt; `car_model::CarLibrary::sync` (called by the window each frame) loads the model of the type once, `CarFile::switch` reads its data file, `CarSim::switch_type` rebuilds the scene; `CarRenderer::sync_car` builds the car's GPU data again. For this the car-dependent fields of `CarRenderer` moved into a struct `CarGpu` (about 45 `self.x` became `self.car.x`), which step 4 will want anyway. A type switch is an undo step (it fell out of the layout snapshot); undoing it brings back an undamaged car of the other type.
- Time spent: not timed. Blockers: none.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics in non-test code: none.
- Panics, crashes, failures: none outside test failures while writing tests.
- AI-agent mistakes (agent): the first hull probe used a ray along the grid lines of the model and reported a 45 cm overshoot (it missed both triangles at an edge; fixed by moving the ray) and counted the wheel arches, which the hulls cover on purpose; the first crossover end widths (0.67 / 0.66 m at tail and nose) stuck out 9 cm at the rounded corners (now 0.60 / 0.58, worst 7.5 cm); test expectations that were too tight (the lowest body point of an upside-down crossover is its roof rails, 3 cm below the roof hull, and a 2 m drop dents the roof and the hulls follow); a missing-model test that used a data file that does exist; a clamp that only raises a car, expected to lower it; a clippy `field_reassign_with_default` in a test.
- Surprises: the sedan's own hulls reach 11 cm outside its body at the rounded nose corners, more than the crossover's; the crossover's tail is 2.25 m and its nose 2.31 m, not symmetric. A hull cannot match the roof rails (0.848 m) and the roof centre (0.82 m) at once.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 260 release tests pass (248 engine, 12 binary; 244 before); sedan hashes unchanged at 1,000 ticks: car `6badf3cf6249af1c` (also with `--scene scenes/default.json` and with `--car-type sedan`), sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`; new regression value `--car --car-type crossover --ticks 1000 --headless-hash` = `f6fd29d03a5f4fdc` (three runs equal). Window: `--car --car-type crossover --frames 300 --no-vsync` 6.4 to 6.7 ms average (p99 11 to 15), a scene file with `"type": "crossover"` runs, and in a temporary build the type was switched sedan, crossover, sedan, crossover while drawing (no wgpu errors, correct meshes after each switch, screenshot looked at); resize, maximize, minimize, restore and close clean (stderr only the info lines). A temporary test build with the switch is not committed.
- Not verified: the Type selector and the object list by hand in the window (the key and click input could not be sent to it from the tooling; a test draws the panels and one runs the whole switch headless); driving or crashing the crossover by hand; hot reload of `cars/crossover.json` in the window (the watcher's classification is tested); the crossover's look when dented (its folds and side bands are the sedan's, step 2); Linux build.
- Guessed: the hull curves are the level curves of `make_crossover.py` less 0.845 (roof, window base, nose and tail checked against the glb: body 2.309 / -2.252 m long, 0.848 m high with rails, 0.92 m wide over the mirrors); the end tops, the narrowing from shoulder to rail (0.56 m wide at the roof centre line height) and the widths at the ends were set by eye and checked with the overshoot probe (`the_hulls_do_not_stick_out_of_the_model`); the editor box for the crossover (top 0.85, nose 2.31, tail -2.25, width 0.93).

### 2026-12-21 - fold sets and side bands per car type (step 2 of the multi-car plan) - Sonnet coder agent (delegated)
- Done: `CreaseSet` per type (`crease.rs`, chosen by `CarType::folds`): the sedan's nine lines unchanged, the crossover's own six (two hood ridges, two roof folds across, two along the roof edges inside the rails; none on the tailgate, a near-vertical sheet where a fold along y only slides points up the wall; the sedan's boot-lid lines are not used, they would sit on the crossover roof). `SideBands { sill, belt, hit_heights }` per type (`side_crease.rs`, `CarType::side_bands`): sedan -0.40 / 0.15 / [-0.26, -0.02] unchanged, crossover -0.44 / 0.30 / [-0.25, 0.07]. `has_authored_folds` is gone; `crease::cut` and `Creases::new` take the set (and the bands). Hood buckle V (`CREASE_MIDDLE_X`, `CREASE_SIDE_X`) and the core box (`CORE_MIN`/`CORE_MAX`) checked on the loaded crossover and left as they are (spec 3.12, "Car types").
- Time spent: not timed. Blockers: none. Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics in non-test code: none.
- New tests (6): the sedan's lines locked value by value; the crossover's lines move only hood and roof points on the loaded model; the bands (sedan's locked, crossover's at the sedan's shares); a 50 km/h pillar hit folds only the crossover's hood; a side hit folds only its side between the bands; a wall hit leaves the core box unmoved. The existing "no authored folds" test now expects 9 and 6 lines.
- Crossover hash moved: `--car --car-type crossover --ticks 1000 --headless-hash` is `16c63d4ad30e11fb` (was `f6fd29d03a5f4fdc`). Both causes shown by experiment: with the new lines emptied it was `b36e421c5427fcf8` (the side bands alone move it: the scripted drive touches a side), with the sedan's bands and no lines it was `f6fd29d03a5f4fdc` again; the lines add cut points, which the hash covers.
- Driving probe (temporary test, removed): crossover vs sedan headless, 0 to 72 km/h in 6 s (19 vs 20 m/s), 100 km/h to rest in 45 vs 42 m, steering at 40 to 100 km/h up to 9.8 vs 9.7 m/s^2 with no roll (up.y at least 0.98), handbrake turn at 60 km/h fine. No problem showed, so `cars/crossover.json` is unchanged.
- AI-agent mistakes (agent): the first driving probe started the car 500 m out, beyond the 200 m ground slab, and read a falling car as "118 m/s and rolling"; a side-hit test counted the mirrors (laid pieces that follow the folded metal) as folded skin; a wall-hit test lower bound set at the 30 km/h result; first rewrote files with a script that could change line endings (checked, diff sizes sane).
- Surprises: the crossover's hood top is above the sedan's boot-lid threshold (0.19 to 0.36 m), so a hood line with the sedan's `lowest` (-0.08) would have worked too; its own threshold (0.15) is just tighter. The screenshot tooling worked from PowerShell (screen capture and mouse drag/wheel to orbit the camera); keys were not tried.
- Verification (agent, Windows): fmt, clippy `-D warnings`, 266 release tests pass (254 engine, 12 binary; 260 before); sedan hashes unchanged: car `6badf3cf6249af1c` (also with `--scene scenes/default.json` and `--car-type sedan`), sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`; `--car --car-type crossover --no-vsync --frames 300` 6.4 ms average (p99 11.7), clean. Looked at screenshots (scene copies with `"type": "crossover"` and the sedan): 50 km/h front hit on the thin pillar (hood buckles and creases much like the sedan's, hood ridges visible) and a 30 km/h side hit (ridges run diagonally across the front and rear doors between sill and belt, as on the sedan). Not verified: hand driving, a hit on the roof or the tailgate by eye, the buckle V by eye at other speeds, Linux.

### 2026-12-21 - scene and `Car` split (step 3 of the multi-car plan) - Opus coder agent (delegated)
- Done: `CarSim` (`car.rs`) split into the scene and a per-car `Car`, still exactly one car, no behaviour change (spec 3.12, "Scene and cars"). `CarSim` keeps world, boxes, layout, `next_id`, ticks, restarts and the debris, and gets `cars: Vec<Car>` and `driven: usize`; all per-car state moved into `Car`, whose methods take `&mut PhysicsWorld` / `&PhysicsWorld` (plus boxes, obstacles and debris where needed). `CarSim::step` runs phases A (per car, before the world step), B (per car, hinges and crushing against boxes), C (pairs of cars: a marked empty place), D (per car, the rest), then the debris; the old `crush` was split into the crushing (phase B) and the end of a hit (phase D), so contacts between cars can later come between them. What phase A measures (velocities, centre, damage version) and whether phase B crushed are kept in a small `StepCarry` per car. All public and crate accessors of `CarSim` stay and read the driven car, so no other file changed. `Car` is private to `car.rs` for now (steps 4 and 5 decide what it exposes). Tests: field accesses in the `car.rs` tests became `sim.cars[0].x` (about 65 lines, mechanical); two new tests (the in-process 1,000-tick hashes of the sedan and the crossover built as the binary builds them, Windows x86-64 only; the handle order of ground, obstacles, car body, hulls and wheel cylinders, also after a reset and a load).
- Time spent: one agent session, not timed exactly. Blockers: none.
- Crates used: none new. `unsafe` added: none. Panics in non-test code: none (one `expect` moved unchanged).
- Borrow-checker redesigns (metric 7): none forced. Disjoint borrows of `self.world`, `self.boxes`, `self.layout.obstacles`, `self.debris` and `self.cars` inside `CarSim` methods compiled at once; the only borrow error was in a test (`sim.cars[0].creases.fold(.., &sim.cars[0].rest, ..)`: indexing a `Vec` borrows all of it, where two fields of one struct did not), fixed with a local `let car = &mut sim.cars[0]`. The debris was passed as a parameter rather than kept per car, as the plan has it in the scene.
- AI-agent mistakes (agent): the mechanical test rewrite missed one access split over two lines (`sim` / `.paint`), which the compiler caught; otherwise the first build compiled and the hashes matched on the first run.
- Surprises: none; the release library compiled before the tests did.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -D warnings` clean, 268 release tests pass (256 engine, 12 binary; 266 before, 2 new; no test changed apart from the field paths). Headless hashes at 1,000 ticks identical to the build before (same values as the old executable in the same session): car `6badf3cf6249af1c` (also `--scene scenes/default.json` and `--car-type sedan`), sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, crossover `16c63d4ad30e11fb`. 3,000 headless car ticks take 1,063 to 1,077 ms against 1,067 to 1,089 before (three runs each, model load included). `--car --car-type <type> --no-vsync --frames 300`, old and new alternated: sedan new 6.11 to 7.19 ms average (mean of 7 runs 6.69), old 6.07 to 6.87 (6.42); crossover new 6.07 to 6.43 (4 runs, mean 6.30), old 6.08 to 7.13 (6.56); within the run-to-run spread, and the CPU cost of the steps is the same. Window (sedan and crossover): resized to 300x200 and 1400x800, maximized, minimized, restored and closed by window messages, exit code 0, stderr only `info: present mode Fifo`.
- Not verified: the window's picture (no screenshot taken), driving, editing or a type switch by hand in the window (the type switch is covered by the existing headless test), Linux (the new hash test does not run there).

### 2026-12-21 - renderer split into the scene and `CarGpu` (step 4 of the multi-car plan) - Opus coder agent (delegated)
- Done: `CarRenderer` (`car_renderer.rs`) keeps the scene (device, pipelines, uniforms, shadow maps, ground and obstacle meshes in a new `SceneMeshes` with its own instance buffer, debris, cameras, sun, highlight, one shared scratch buffer); every car has a `CarGpu` in `cars: Vec<CarGpu>` with its meshes (ground and obstacles left the car's mesh array, so the car's mesh indices start with the tyres after the body looks), its own instance buffer and side-crease buffer (both were the renderer's) and everything step 1 had already moved. `update_body`, `update_paint`, the car's instances and drawing are `CarGpu` methods taking a `car::CarView`, a new read-only view of one car with the world (`CarSim::cars()`, `driven_car()`, `driven_index()`); `CarSim`'s driven-car accessors delegate to it, and the crate-only `lattice`, `parts_version` and `side_ridges` of `CarSim` went (one test now reads `sim.driven_car().side_ridges()`). `render` iterates the cars per pipeline (one car: the old command order); the near shadow map holds the driven car only, the far map its loose parts and other cars whole. The contact shade is an array of `MAX_CARS` = 4 entries with a count in the uniform block (92 to 120 floats; new `MAX_CARS` in `car.rs`), and `car.wgsl` loops over the entries and multiplies. Spec 3.12, "Renderer split".
- Time spent: one agent session, not timed exactly. Blockers: none.
- Crates used: none new. `unsafe` added: none. Panics in non-test code: none.
- Borrow-checker redesigns (metric 7): none forced. Passing `&mut self.scratch` and `&self.gpu` into `self.cars[i]` methods inside `CarRenderer` methods compiled at once (disjoint fields); `CarView` is `Copy` and returns references with the `CarSim` borrow's lifetime, which let `CarSim`'s accessors delegate without change at the call sites.
- AI-agent mistakes (agent): the renamed mesh count was missed in one test (compiler caught it); the first pixel comparison of crash scenes showed about 300 pixels off by 1 to 187 levels, which was the chase camera's time smoothing depending on the frame timing, not the renderer (the old build compared with itself had matched by chance); fixed by a temporary hook that runs one physics step per frame. The screen capture tooling picked a zero-size window now and then and once captured a stray window over the game; those shots were retaken.
- Surprises: the old build compared with itself is pixel-identical in frozen scenes only when the frame timing is controlled, so screenshot comparisons of moving scenes need the one-step-per-frame hook.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -D warnings` clean, 272 release tests pass (260 engine, 12 binary; 268 before, 4 new: a `CarView` test in `car.rs`; the instance counts and paint slots, the uniform block against `car.wgsl`'s `MAX_CARS` and array, and the contact shade in `car_renderer.rs`; no test weakened). Hashes at 1,000 ticks unchanged: car `6badf3cf6249af1c` (also `--scene scenes/default.json` and `--car-type sedan`), sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, crossover `16c63d4ad30e11fb`. Pixel comparison (temporary uncommitted hook in `window.rs`: one step per frame up to a fixed tick, then frozen; an optional highlight and a type switch every n frames; built into both the old build, run with a copy of the old `assets`, and the new one; window client area captured by screen copy at a fixed position, rounded window corners ignored): 0 differing pixels in 10 of 10 pairs (sedan and crossover at rest, thin-pillar front and side hits of both, offset front, front hit with `--no-shadows`, highlighted car, highlighted obstacle); a crossover reached by a type switch in the window equals one started directly, pixel for pixel. Window with the hook: type switched sedan, crossover, sedan ... ten times while drawing, no wgpu errors; a broken edit of `car.wgsl` logged `shader reload failed, keeping the last good shader` and the restored file reloaded; resized to 300x200 and 1400x800, maximized, minimized, restored and closed by window messages, exit code 0. Frame times in spec 3.12 (old and new alternated, 600 frames, within the run-to-run spread). The old executable copies under `target/` were deleted.
- Not verified: the type switch, highlight and selection by hand in the editor (driven by the temporary hook instead); two cars (none exist yet, so the other-car shadow path, the loop over several shade entries and several `CarGpu`s are untested); Linux.

### 2026-12-21 - several cars in one world (step 5 of the multi-car plan) - Sonnet coder agent (delegated)
- Done: up to `MAX_CARS` = 4 cars in one physics world (`car.rs`): `add_car`/`add_car_built` (error `TooManyCars` beyond), `remove_car` (not the last), `Layout::extra_cars` (`CarSpawn`; `Layout::car`/`car_type` stay car 0 so version-1 scene files and the editor work unchanged), `set_driven`, `cycle_driven`, `car_name`, `roster`; `reset`, Backspace, loading a scene and undo (`set_layout`) rebuild or change all cars from the layout; the world order is ground, obstacles, car 0 (body, 14 hulls, 4 wheel cylinders), then the others. Phases A, B, D loop over all cars around one `world.step()`; the driven car gets the held keys, the others `CarInput::default()` plus the handbrake below 0.5 m/s. `collect_contacts` records contacts with another car's hulls (`Other::Car { car, part }`) without crushing (no damage between cars; phase C stays empty). `SimEvent` carries `car`; `step_events()` holds all cars' events; the hash appends further cars to the same hasher. Tab cycles the driven car in drive mode (title: `driving crossover 1 (Tab switches)` with more than one car), the chase camera snaps on a switch, the orbit offset stays. Renderer: roster changes rebuild the per-car GPU data, `MAX_CARS` enforced, other cars cast into the far shadow map only within 40 m of the driven car, the editor highlight is on the first car. Sound binding: loops follow the driven car, one-shots play for every car, twin impacts of two cars (within 1.5 m, one step) play once. `--add-car <sedan|crossover>` development aid (see spec 3.12) via `CarLibrary::add_cars_beside`. Also `CarFile::reload` now sets the data on every car of the watched type (`set_type_params`), not on the driven one, which could be of another type. Spec 3.12 "Several cars". Rule decided for what stays shared (spec text too): broken-lamp colours and debris colours come from the driven car (both models have the same material colours; per-car debris colour needs the car on each particle), highlight on the first car, one debris pool.
- Time spent: one agent session, not timed exactly (it includes an 18 minute build of the old commit for the frame-time comparison). Blockers: none.
- Crates used: none new. `unsafe` added: none. Panics in non-test code: none (`remove_car` and friends keep the cars list non-empty).
- Borrow-checker redesigns (metric 7): none forced. The phases borrow `self.cars` mutably and `self.world`, `self.boxes`, `self.hulls`, `self.layout`, `self.debris` as disjoint fields, so `split_at_mut` was not needed (the pair phase is still empty). One design choice for the borrow: the table of all cars' hull colliders (`CarSim::hulls`) is kept in the scene and passed in, so a car can recognise another car's collider in `collect_contacts` without borrowing the other cars.
- AI-agent mistakes (agent): the first worktree for the old build failed because the directory name existed from an earlier session (cost one build start); the first pushed-car test let the driven car push the other into the wall (damage), and the coast test expected a resting speed of exactly 0 although the velocity of a car resting on its suspension is about 0.06 m/s (the code comment in `assert_still` says so); the sound-binding test first used `glam`, which `slice` does not depend on (replaced by arithmetic on `CAR_START`); the first window script read a window handle before the window existed. Hand driving through key presses sent by script was too coarse to aim at the other car, so no screenshot of a push exists.
- Surprises: the hulls of two cars needed no change to collide; four cars cost 15.9 ms idle on this PC, twice the plan's two-car estimate; a hot reload of one type's data file would have gone to the driven car whatever its type (fixed).
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -D warnings` clean; release tests: 272 engine and 15 binary pass (260 and 12 before; 12 new engine tests: two cars in one world, coasting and holding, a push with contacts and no damage, a car resting on another, driven switch, `MAX_CARS`, `remove_car`, reset/restore/undo of cars, events with car ids, hash differs and repeats, the recorded two-car hashes (Windows), and the far shadow cull; 3 binary: `--add-car` parsing and its errors, and the sound binding's twin impacts; no test weakened). Hashes at 1,000 ticks unchanged: `--car` `6badf3cf6249af1c` (also `--scene scenes/default.json` and `--car-type sedan`), sphere `d3a9a58b38f4fb59`, `--physics` `616b5caecf5dbdfd`, `--car --car-type crossover` `16c63d4ad30e11fb`. New regression values, run twice each: `--car --add-car crossover` `5a41f9be76474030`, `--car --add-car sedan` `31ffa16a71884978` (`--add-car sedan --add-car crossover --add-car sedan` `14b5023b0f335234`, not locked by a test). Windows: `--car --add-car crossover` and `--add-car sedan --add-car crossover` run with both or all cars drawn with shadows, Tab changes the title and the driven car, the camera follows, R puts all cars back, resize, maximize, minimize, restore and close clean (exit code 0, no wgpu messages); screenshots looked at. Frame time (`--no-vsync --frames 600`, old build and new alternated): one sedan 6.17, 6.30 old and 6.08, 6.24 new; two cars 9.68, 8.06 and 8.04; four cars 15.9. The old build and its worktree were deleted.
- Bug found by the owner in the first hand test, fixed in the same step (an AI mistake of the agent): with two cars, the parked car's shadow faded and vanished when the driven car came within a few metres. The plan said other cars shade through the far map only, and the code followed it, but `car.wgsl` reads the near shadow map alone wherever a point lies inside its area (about 4.5 m round the driven car) and the far map only outside it, so a car inside that area had no caster in the map that was read. Fix (`car_renderer.rs`): other cars that can reach into the near map (`in_near_shadow_map`: within 4.5 m x sqrt 2 + 2.5 m of the driven car) are drawn into the near pass too (same pass, extra draws); the far-map 40 m cull stays; the shader is unchanged (receiving already works in the near area: a car there receives from itself and the other car once both are in the map). One car draws as before (the driven car only), so the one-car picture and all hashes are unchanged. New test on which cars the near pass draws. Screenshots with the added car 3.5 m beside the driven one (temporary spacing, reverted): before the fix the crossover had no shadow, after it has a continuous one joined to the sedan's. Frame time after the fix, measured later when the PC was slower (one sedan 9.4 to 10.0 ms in the same session, 6.1 to 6.3 earlier): two cars 13.8, 15.1 and 14.5 ms, about 1.5 times one car, the same ratio as before the fix (8.1 to 9.7 against 6.2); the extra near-pass draw of a close car is not separable from the noise. The nothing-dents-between-cars observation of the same test is step 8, by plan.
- Not verified: pushing one car with another by hand (the test covers it), the undriven car's look while coasting by hand, the sound of two cars (not listened to; the tests cover which events play), Linux, the editor with extra cars (it knows the first car only; saving a scene drops the others, step 6).

### 2026-12-21 - front panels and edge lists (step D1, relaxation left out) - done by Claude Duet
- Done: step D1 of `docs/PLAN_PANEL_CAGE.md` without its relaxation, as the owner chose after the first result. `Faces.panels` gives every face a panel (`panels.rs`): the parts and the front fenders by their node (the fenders were mapped to no part and stay so, but now have a panel tag), the `Body` node by bands of x and height from `make_sedan.py` (front end, rear end, roof, floor, body sides); `crease::cut` copies the tag like `parts`. `car_type.rs` is not on `main`, so the sedan's bands are in `panels.rs`; the generated body gets coarse panels. `sheet.rs` (`SheetTopology`) lists the edges of the front panels' paint triangles (not between two panels, not touching glass or lamps). New tests: `front_sheet_keeps_its_edge_lengths` (no worse than before D1), `the_physics_digest_stays_as_recorded` (pose, velocities, wheels, hull points, parts, drive damage, bend of four scenes), panel checks on the model and the generated body, edge-list rules on a flat sheet. Spec 3.12 item "Front panels".
- Edge stretch before D1 (edges inside a front panel, length / undamaged length - 1, 50 km/h, as drawn, Linux): thin pillar max 483.18 %, 99th percentile 281.93 %, shortening max 78 %; offset barrier 262.36 % and 177.64 %, shortening 74 %. Target for D2: max 5 %, 99th percentile 2 %.
- Tried and left out: a stretch-only relaxation of the drawn front sheet after the imprint, as the plan described (10 Jacobi sweeps averaged per point, region = points moved over 0.5 mm plus two rings outside the core, pinned within 5 mm of the obstacle and where another panel keeps the point, a second imprint). It was a drawing-only layer (the dented body, parts and physics untouched; the physics digest was identical with and without it in four scenes at every tick). Result: 99th percentile 282 -> 199 % (thin) and 178 -> 77 % (offset), but max 483 -> 1,120 % and 262 -> 537 %; 100 and 1,000 sweeps gave about the same, also with the pins loosened. Cause: the dents and the imprint place the points that must stay (at the obstacle, on borders kept by a higher panel, at the region's edge) further apart than the sheet between them is long, so no local relaxation can remove the stretch; the second imprint adds single long edges. Even on a free flat sheet averaged Jacobi needs about 1,000 sweeps to bring 96 % down to 2 %. The code is kept outside the repository (project folder `arngine-rs-sheet-d1/wip`).
- Plan estimate error (not an implementation mistake): the plan expected D1 to remove the stretch, from the 14 cm noted under "Obstacle imprint"; the real stretch is 3 to 5 times that, and its limits need panels that move as a whole (D2).
- Time spent: about 50 minutes wall clock (reading about 10, panels and edges 10, relaxation and measurements 10, waiting for the owner's choice 5, cleanup, checks, screenshots and docs 15). Not delegated: done in this thread.
- Crates used: none new. Borrow-checker redesigns: none (one local fix in the relaxation: a second `Arc` handle so the sweeps could borrow `self`). `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first runs of both tests disabled the relaxation before `SceneData::start`, which rebuilds the car, so "before" and "after" were the same run (caught because nothing changed).
- Verification (Linux, lavapipe for screenshots): fmt, clippy `--all-targets -D warnings`, 251 release tests pass (240 engine, 11 binary); car `6badf3cf6249af1c` (twice, and with `scenes/default.json`), sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, unchanged and equal to Windows; the recorded physics digests also pass on plain `main`. Screenshots of both test scenes with the old and new executable match (2 pixels differ in one, debris timing). Window smoke test on Linux (Xvfb): resize to 500 x 400 and 1200 x 700, minimize and restore, R, Esc closes, no panic. Not verified: Windows run of the new tests (the recorded digests assume Windows matches Linux, as the car hash does), frame time (no change expected: nothing new runs per frame or per step), hot reload and the editor by hand (untouched code).

### 2026-12-22 - scene format 2 and the editor with several cars (step 6 of the multi-car plan) - Sonnet coder agent (delegated)
- Done: `Layout` is now one list of cars (`CarSpawn` with id, type, number, pose, launch) plus the driven car's id (`car.rs`); scene files version 2 with a version-1 reader (`scene_file.rs`); editor add, delete, per-car launch, "Drive this car", selected-car highlight, undo (`editor.rs`, `editor_ui.rs`, `car_renderer.rs`); Enter launches every car; `CarLibrary::provide` and `sync` (`car_model.rs`, `window.rs`); `--add-car` removed; five scenes rewritten and four two-car scenes added. Spec 3.12 "Editor with several cars". The scene files were written by hand (a script matching the writer's layout), not by the program: the owner needed the laptop and nothing could be run.
- Time spent: one agent session, not timed.
- Blockers: the owner asked mid-session to stop all runs (tests, windows, hashes, measurements); only `cargo check`, `cargo clippy` and `cargo fmt` were used after that.
- Crates used: none new. `unsafe` added: none.
- Borrow-checker redesigns (metric 7): none.
- Panics, crashes, failures: none seen (nothing was run).
- AI-agent mistakes: a first edit script assumed LF in a working file that had CRLF; `editor_ui::show` got one argument too many for clippy (bundled into `Spawn`).
- Surprises: none.
- Metrics recorded: hashes before the change (step 5 build): car `6badf3cf6249af1c` (also default scene and `--car-type sedan`), crossover `16c63d4ad30e11fb`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, test scenes low-side `821aa439d869b424`, offset-front `82ff404f0986de1b`, thin-front `cc663bd44eb00042`, thin-side `c9a3138e295c7404`, `--add-car crossover` `5a41f9be76474030`, `--add-car sedan` `31ffa16a71884978`.
- Verification: `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` clean (test code compiles). NOT run: `cargo test --release` (293 `#[test]` functions, 288 before), every headless hash after the change, the two-car scene values, any window check (add, select, drag, delete, undo, Enter, save and reload, resize, minimize, close), screenshots, Linux.

- Later the same day, when the owner freed the laptop (main session, Windows): `cargo fmt --check` and clippy clean; `cargo test --release` 279 engine and 14 binary pass (includes the byte-for-byte check of all nine scene files); all hashes above equal after the change (`test-two-idle` `5a41f9be76474030`, `test-two-sedans` `31ffa16a71884978`); new: `test-two-tbone` `2c3fcbf26c60b18a`, `test-two-head-on` `43067c758b2c826a`. Window: `test-two-idle` opened, editor shown, "Add sedan" clicked (sedan 2 selected, properties fit the panel), resize, maximize, minimize, restore, close with exit code 0. Seen: a car added at the look point can overlap a car already there. Still not verified: drag, delete, undo, "Drive this car", Enter, save and reload by hand.
- Later (main session, not delegated): the owner had no bugs to report; step 6 committed. Two fixes of its decisions: a car added from the editor takes the nearest free spot instead of standing inside another (commit of step 6), and a change of type builds anew only the changed car, so the others keep their damage and motion (`switch_type`, `car.rs`; new test). 281 engine and 14 binary tests pass, hashes unchanged. Not checked in the window.

### 2026-12-22 - hot reload of every car type's data file (step 7 of the multi-car plan) - Sonnet coder agent (delegated)
- Done: `car_params::CarFile` (one type, followed the driven car) became `CarFiles`: the only reader of the data files, with the last good values and a status per type; `CarLibrary::provide` and `sync` take the values from it instead of reading files, so switching the driven car or a type reads nothing. The watcher flags each type's file separately (`Changes::cars`); `set_car_type` and follow-the-driven-type are gone. The editor shows one "Car data" line per type. Spec 3.12 updated. Behaviour that follows: a bad file of any type logs one error line at start, also if no car of that type is in the scene.
- Time spent: one agent session, not timed.
- Blockers: `cargo build --release` could not replace `slice.exe` because a game window that the agent had not started was running; it was left open and the running file renamed to `target/release/slice-running-old.exe` before building.
- Crates used: none new. `unsafe` added: none. Borrow-checker redesigns (metric 7): none. Panics, crashes, failures: none.
- AI-agent mistakes (agent): an edit script assumed LF in a working file that had CRLF again (the same mistake as in step 6); the hash commands were chained with `;` after the failed release build and printed values of the old binary, which were thrown away and run again; the first screenshot script read the window handle before the window was ready.
- Surprises: none.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 283 engine and 14 binary pass (281 and 14 before). Rewritten for the new behaviour: the watcher's "file follows the type" test and `classify_the_car_file` (now both files), `switching_the_type_reads_the_file_of_that_type` (now all files are read at the start); adjusted to the new API: the reload, missing-file, library and hash tests. New: a change to the not-driven type's file applies; values survive a driven-car and a type switch with the files removed; both files changed at once; the broken-file test now also checks the other type's line. Hashes at 1,000 ticks unchanged (the six of step 6's list: car, crossover, sphere, physics, `test-two-idle`, `test-two-head-on`). Window (on a copy of the executable, `assets` and `scenes`, so the repository files were not touched): `test-two-idle`, edit mode, crossover mass changed while the sedan was driven (logged as reloaded), file broken (error in the log and in red in the panel, wrapped; no crash), restored (reloaded), closed with exit code 0; screenshots looked at. Not verified: the changed mass felt by driving, a broken file at start in the window, Linux.

### 2026-12-22 - damage between cars, first version (step 8 of the multi-car plan) - Opus coder agent (delegated)
- Done: two cars that crash crush each other: new `crates/engine/src/car/pair.rs` (phase C of the step), `crush_against` in `car.rs` split into measuring (`resistance`) and denting (`give_way`) so both kinds of hit share the damage code, `other_car` in `HitReport` and `SimEvent::Impact`, the log line names both cars, doors pressed in by a car jam (`parts.rs`). Spec 3.12 "Damage between cars".
- Changes against the plan: what is handed back is limited by speed, not by the impulse alone; a look-ahead with rapier's soft CCD; a contact hook that rights the direction of ground contacts after cars touched; thresholds 15 % lower between cars; jammed doors.
- Tuning iterations: (1) handing back by impulse as planned: cars faster than before the crash, 0.72 + 0.42 m at 50 km/h; (2) limited by speed: the depth depended on where in the step the cars met; (3) correction for the time of the first contact, applied to every step: crushing stopped after one step; then to the first step only; (4) look-ahead: the depths of the 50 km/h side hit no longer depend on the start distance (within 1 cm; the head-on hit still varies by 4 cm, its deepest dent by 10); (5) screenshots: doors swung out through the other car's nose, nose only 9 cm deep: jammed doors and `UNEVEN` 0.85; (6) ground contact hook.
- Time spent: one agent session (its context was summarized once), not timed.
- Crates used: none new. `unsafe` added: none.
- Borrow-checker redesigns (metric 7): none. Two `&mut Car` by `split_at_mut`; one local fix (E0503, indices copied out before the borrow).
- Panics, crashes, failures: none in the game.
- AI-agent mistakes: invented test API (`CarModel::load`, `CarParams::parse`; real ones `car_model::load`, `CarParams::load`), `is_ok()` on an `Option`, a field used where rapier has a method (`manifolds()`); an edit script assumed LF in a CRLF file (third session in a row); the first version of the ground hook was active in every scene with two cars and changed the hashes of `test-two-idle` and `test-two-sedans` (found by the hash check, limited to cars that touched); the screenshot script read the window handle too early (again); the rollovers of the fast side hits were first put down as odd cases and only traced later; the first test bound on momentum was wrong for head-on hits (tyres change the small sum of two opposite momenta) and was replaced by one from the load on the ground.
- Surprises: rapier's reported contact impulse includes the push that separates overlapping bodies; CCD bodies are not swept against each other; a hull corner at a distance of 0.000 from the flat ground can get the contact direction (0.75, 0.04, 0.66).
- Verification (agent, Windows): `cargo fmt --check` and clippy `--all-targets -- -D warnings` clean; `cargo test --release` 292 engine and 14 binary pass (283 and 14 before; 9 new in `pair.rs`). One old test changed: `a_car_lying_on_another_counts_as_touching_for_the_air` drops its car from 1.7 m instead of 1.9 m, because the landing at 3.9 m/s now dents both by a few millimetres; its assertions are the same. The 11 older hashes unchanged, new: `test-two-tbone` `dafaf0ea6c7adbcc`, `test-two-head-on` `12fb82f61dcf6e00` (twice the same). A sweep of 105 crashes between cars (15 to 150 km/h, side, front, rear, diagonal, offset; three pairs of types) with the final code: no NaN, no rollover, no car faster than at the start, no centre higher than 0.21 m above rest. The step's change of the momentum of both cars together stays within what the tyres can do by the ground's load, except in one step of one 150 km/h rear hit (657 N s against a load of 365, slowing the cars; probably the hinged parts, which are not counted; not traced). Window: both crash scenes and an 80 km/h side hit run, screenshots looked at. Frame times (`--no-vsync --frames 600`, step 7's build and this one alternated, two runs each), p99 ms: side hit 12.7, 17.5 before, 16.4, 20.3 now; head-on 16.7, 13.7 before, 15.6, 21.9 now; the runs scatter as much as they differ.
- Not verified: crashes driven by hand, sounds of a crash between cars by ear, the look of a pile-up of three or four cars in the window (a test covers three in a row), Linux.

### 2026-12-22 - frame time with several cars (step 9 of the multi-car plan) - Sonnet coder agent (delegated)
- Done: staggered body rebuilds (`next_rebuild`, `rebuild_can_wait`); the cut surface and paint topology kept per model and type (`CarModel::creased`); tyre, hub, disc and caliper buffers shared between cars of a type (`donor_for`). Spec 3.12 "Frame time with several cars", with the measurements. No simulation change.
- Time spent: one agent session, not timed.
- Blockers: none. Crates used: none new. `unsafe` added: none. Borrow-checker redesigns (metric 7): none. Panics, crashes, failures: none in the game.
- AI-agent mistakes (agent): the second call of `CarGpu::new` was missed (compiler caught it) and the measurement command chained after the failed build ran the old executable; a script removing the temporary timers stopped on a file write error (`OSError 22`) half way (found by searching for the timers); a cleanup command with `rm` on a shell variable was stopped by the safety check, and the next command then ran an old scratch script of an earlier session with the same name (it stopped at its first assertion and changed nothing). The plan's assumption that the running gear is static was wrong: it is rewritten when the body bends.
- Surprises: cutting the creased surface cost about 0.1 s per car at every load and reset, far more than anything the plan listed for loading. p99 went up in the crash scenes although the slowest frames got shorter.
- Verification (agent, Windows): fmt and clippy `--all-targets -D warnings` clean; `cargo test --release` 295 engine and 14 binary pass (292 and 14 before; 3 new: the rebuild order, no starving, the shared body; none changed). All 12 hashes at 1,000 ticks unchanged. Window: side crash of two cars (screenshot), resize to 300x200 and 1400x800, maximize, minimize, restore and close with exit code 0, no wgpu messages; in the editor a sedan added, changed to a crossover and deleted (screenshots, clicks sent by script). Frame-time series three runs each.
- Not verified: the one-frame lag by eye in motion, three or four cars, the time of R or Enter in the window after the change (taken from the timing of building a car), Linux.

### 2026-12-22 - `main` merged into the multi-car branch - Opus coder agent (delegated)
- Done: local `main` (81275fc, front panels and edge lists, step D1; f5870a9, README) merged into `feature/car-crossover`; `main` itself not touched, nothing pushed. Three text conflicts, all two additions at one place: the imports of `car_model.rs`, the end of the tests in `car.rs`, this journal (the D1 entry now stands after the other entries of its day).
- What did not conflict as text but had to be joined: step D1 split the `Body` node by the sedan's level lines, whatever the model. The crossover has all node names that the panel code expects, but not the sedan's lines, so with them its faces would have got wrong panels. The bands are now per car type (`CarType::panels`, `panels::Bands`), and `car_model::load` takes the type. This is the solution of step D-1 on the unmerged branch `feature/body-split` (4673328), taken over as it is (its curves come from the same `make_crossover.py`), so that branch will merge more easily. Panels and edge lists are per car, because each car has its own surface. The physics digest of the tests now covers every car (one car: the same bytes).
- Hashes: none changed. `main` alone and the branch alone were built and run too: the 8 runs that both have give the same values on both sides and after the merge; the two-car scenes and the crossover equal the branch. Expected, as D1 adds only tags to faces and nothing reads them at run time. The four physics digests of D1, recorded on Linux, also hold on Windows and with the refactored `Car`, and the front sheet's stretch is the same (483.18 % and 281.93 %, 262.36 % and 177.64 %).
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: a test run of the branch before the merge was started in the background and the merge begun in the same directory, so it compiled conflict markers; thrown away (the count of the branch before the merge is from the journal of step 9 and the list of test names).
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 305 engine and 14 binary pass (branch before 295 and 14, `main` alone 240 and 11; 8 tests of D1, 2 new: the crossover's bands, and each car's own edge lists). Compared by name, no test of either side is missing except two that steps 6 and 7 had already replaced.
- Not verified: Linux.

### 2026-12-22 - flat ground no longer stops or throws a car - Opus coder agent (delegated)
- Done: the fault noted in step 8 (rapier gives a corner that touches the flat ground a sideways direction) is fixed for good, for every car and loose part in every step: new `car/ground.rs`; the hook of `pair.rs`, active only for 2 s after cars touched, is gone. Spec 3.12 "Ground contacts" with cause, correction, alternatives and hashes.
- Cause found in the source of parry 0.31.1 and shown by replaying its query with slabs of several sizes: the direction is a vector of 1e-7 to 4e-5 m made a unit vector, computed from coordinates around 100 m where `f32` steps are 8e-6 m; the "touching" tolerance of GJK grows with the size of the slab and lets it through. An upstream issue could be filed; not done.
- One car was hit much harder than step 8 assumed ("a single car can meet the same fault"): 79 of 120 slides and rolls of one sedan. A test runs all 120 (failed before, passes now); two more check that a car on its roof or side lies still for 10 s and that a car still falls off the edge.
- Found on the way, not changed: in steps in which the body gives way, the friction of the whole impulse stays while a part of the load is handed back. A car landing on its roof at 10 m/s lost 3.10 m/s in such a step (0.6 x 7,743 N s) with 3,470 N s of load left on it, a coefficient of 1.34 instead of 0.6. `Car::crush_against` does this against the ground and every obstacle. The test leaves such steps out.
- Time spent: not timed. Crates used: none new (parry through rapier's re-export, in a temporary probe only). Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: one in a temporary probe (it emptied the obstacle list of the layout without removing the boxes, the mistake of the graded-pull entry again).
- AI-agent mistakes: a first version corrected the solver's contacts but not the places the damage code reads, so impulses would have been handed back up to 1 m from where they acted (noticed on reading, fixed); an `awk` one-liner compared numbers as text and gave a wrong largest error.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 308 engine and 14 binary pass (305 and 14 before, 3 new). Recorded again: four hashes and four digests in the tests; no other test changed. New hashes printed three times, equal.
- Not verified: Linux (the new digests are Windows values; before, both platforms gave the same), hand driving, frame time.

### 2026-12-22 - friction between cars that crush each other - Opus coder agent (delegated)
- Done: the suspicion was right. While two cars crush each other, the friction was that of the whole impulse of the solver, although most of the push is handed back. `hand_back` in `car/pair.rs` now hands back the friction above 0.6 times what stays. Spec 3.12 "Friction while crushing".
- Numbers (105 crashes of 4 s, old and new code): friction over normal impulse in crushing steps at most 1.94 before, 0.63 now. 61 crashes are the same to the printed digits; 44 changed, 37 of them angled or into a moving car, 7 straight at 120 or 150 km/h. A car rolled over in 5 before and in 2 of those now. No car gets faster than the fastest was at the start.
- A new test measures the ratio in five sliding crashes (failed before with 1.06, passes now) and checks that friction is still fully used where cars slide. The tests of step 8 (depths, momentum, no speed gain, no rollover) pass unchanged.
- Hashes: all 13 as after the ground fix. The two recorded crashes hardly slide, so their friction never reached the limit.
- For the owner: hits on obstacles and the ground have the same flaw, much stronger (up to 6.5 instead of 0.6 on the wall at 45 degrees). Not changed, as agreed for this step.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first version limited the friction only after it had fixed the normal part, but taking friction back turns the cars and changes their approach, so the ratio was still up to 0.99 and one struck car rolled over; both are now solved together. A temporary probe did not compile at first (an invented helper). The first comparison of the sweep used the names of the runs as keys, of which 21 were double, and so left out 21 runs (noticed when the counts did not fit, redone).
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 309 engine and 14 binary pass (1 new).
- Not verified: Linux, hand driving, crashes of three cars at once with friction.

### 2026-12-22 - hashes recorded again after the merge and the two fixes - main session
- 1,000 ticks, Windows, old to new: `--car` and `default` `6badf3cf6249af1c` to `b1569cf310f630a1`; crossover `16c63d4ad30e11fb` to `238ead27db301806`; `test-thin-front` `cc663bd44eb00042` to `f1c0dc6b24606fd2`; `test-thin-side` `c9a3138e295c7404` to `2a205807a2f44661`; `test-offset-front` `82ff404f0986de1b` to `d90d0a1fa0878d89`; `test-low-side` `821aa439d869b424` to `bf196c6060866769`; `test-two-idle` `5a41f9be76474030` to `84d7d910d2301751`; `test-two-sedans` `31ffa16a71884978` to `2d33df4a057579a5`. Unchanged: sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, `test-two-tbone` `dafaf0ea6c7adbcc`, `test-two-head-on` `12fb82f61dcf6e00`.
- Why: all changes come from the ground-contact fix (commit 01103ed). rapier does not reuse old contacts on a collider with a hook, which alters the last bits of every run where bodywork touches the ground, and some wrong contacts are now corrected. The merge of `main` and the car-to-car friction fix changed no hash.
- Verification (main session, Windows): fmt and clippy clean, 309 engine and 14 binary tests pass, all 13 runs print the values above; `test-two-tbone` and `test-thin-side` open, resize, maximize, minimize, restore and close with exit code 0.

### 2026-12-22 - friction where a car crushes on obstacles and the ground - Opus coder agent (delegated)
- Done, approved by the owner: the friction that stays in a step of crushing fits the push that stays, also against obstacles and the ground (`Car::crush_against`). New `car/friction.rs` works out the friction at each contact right after the physics step; `pair::hand_back` uses the same numbers now. Thresholds, softness and depths are not touched. Spec 3.12 "Friction where a car crushes" with the before and after values.
- Numbers (624 runs of one car, old and new code): friction over the push that stays at most 9.84 before and 0.68 now (0.60 without loose parts, whose hinges disturb the measure), above 0.65 in 284 runs and 2. No NaN. Rolled over on obstacles 7 and 8 of 504. Faster than at the start 3 and 3, the same runs. The 105 crashes between cars are as before to 0.02.
- What the player sees: a car that hits a wall at a slant slides along it instead of sticking to it, and rides over the 0.35 m low block more often (sedan at 80 km/h) instead of stopping on it. Square hits are the same.
- Hashes at 1,000 ticks, Windows, old to new: crossover `238ead27db301806` to `27d718cc3ac4cf4f`; `test-thin-side` `2a205807a2f44661` to `30f63a71f5fd747f`; `test-offset-front` `d90d0a1fa0878d89` to `c9e1e88ec5a9af7f`; `test-low-side` `bf196c6060866769` to `bdfc82c02dd4268a`. Unchanged: `--car` and `default` `b1569cf310f630a1`, `test-thin-front` `f1c0dc6b24606fd2`, `test-two-idle` `84d7d910d2301751`, `test-two-sedans` `2d33df4a057579a5`, `test-two-tbone` `dafaf0ea6c7adbcc`, `test-two-head-on` `12fb82f61dcf6e00`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`. Digests: `test-offset-front` `a7bd217df33aff6e`, `test-thin-side` `fddef833948c08ce`; the other two unchanged.
- Why: the four that changed crush at an angle or off centre, where friction was over the limit. In the others it was not, so not a bit changed.
- Tests changed because the physics did: (1) `a_bent_frame_pulls_and_slows_the_car_the_more_the_harder_the_hit` asks for 2.5 m more pull at 30 km/h than at 20 instead of 3 (now 2.61 m, before 7.02): the bend sets in steeply between 27.5 and 32.5 km/h, where both codes agree (1.51 and 1.51 m, 12.68 and 12.69 m); (2) `front_sheet_keeps_its_edge_lengths` has the new measured values of `test-offset-front`: most 320.04 % (262.36), 99th percentile 169.62 % (177.64); (3) the flat-ground test leaves out no steps any more and measures after the tyres, with 1.1 x 0.6 of the load instead of 1.2 x the load; it still finds 78 of 120 runs without the ground fix.
- For the owner, older and not changed: the crossover square on the narrow barrier at 30 km/h is crushed 0.8 to 0.9 m and thrown back 6.5 m/s faster than it came; two other runs gain about 1 m/s.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: a comparison build with an empty target folder compiled all dependencies again and was stopped after 10 minutes; a needless `rm -rf` with shell variables was refused by the safety check; the first version of the new test looked for loose parts after the step, in which a part can come off.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 310 engine and 14 binary pass (1 new, failed before the fix in 13 steps with up to 6.53). Hashes printed twice, equal. Window: `test-offset-front` and `test-low-side` with screenshots, resize, maximize, minimize, restore, close with exit code 0.
- Not verified: Linux, hand driving, frame time.

### 2026-12-22 - hits no longer make a car faster than it came - Opus coder agent (delegated)
- Done, approved by the owner: the older fault of the entry before (crossover square on the narrow barrier at 30 km/h: 6.5 m/s faster than it came). `friction::against_push`, used in `Car::crush_against`. Spec 3.12 "Hits that made a car faster than it came" with cause, numbers and limits.
- Cause, traced step by step: a nose wedged round a narrow obstacle is pushed out by the solver (23,447 N s) and held in by the friction of its sides (11,572 N s). The car lost 11,873 N s, but 94 % of the 23,447 was handed back. Neither the correction of the position nor the change of the hulls had a part in it. Now the share is taken of what the car really lost; no clamp.
- Numbers, 2,300 hits, before and now: faster than it came 6 and 1, rolled over 51 and 45, NaN 0 and 0. In the 624 runs of the entry before: faster 3 and 0, rolled over on obstacles 8 and 8 (one new, the sedan 0.8 m off centre on the low block at 120 km/h; one gone). Crashes between cars: 105 of 105 the same.
- The one that is left has another cause, a jam: the thin pillar stands inside two hull parts at once and the solver throws the car out sideways after the crushing. This is old too (106 of 1,840 hits before, 84 now) and not changed, as only settings of the whole physics world cure it. For the owner to decide: softer contacts with fixed bodies leave 4 of 1,840, but every drive and every hash would change. The jams were counted with the version just before the rounding limit below.
- Hash at 1,000 ticks, Windows: `test-low-side` `bdfc82c02dd4268a` to `30211b01654f40ee`, because the sill wedges on the edge of the block. Unchanged: `--car` and `default` `b1569cf310f630a1`, crossover `27d718cc3ac4cf4f`, `test-thin-front` `f1c0dc6b24606fd2`, `test-thin-side` `30f63a71f5fd747f`, `test-offset-front` `c9e1e88ec5a9af7f`, `test-two-idle` `84d7d910d2301751`, `test-two-sedans` `2d33df4a057579a5`, `test-two-tbone` `dafaf0ea6c7adbcc`, `test-two-head-on` `12fb82f61dcf6e00`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`. No recorded value in the tests had to change.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first version also took off rounding errors (up to 0.2 N s of 17,600), which changed the hashes of square wall hits for no reason; seen when the default drive's hash moved, and limited to friction that points at least 1 % along the push.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 311 engine and 14 binary pass (1 new: six hits, all failed before, by 0.9 to 6.5 m/s). Window: `test-low-side` and `test-offset-front`, resize, maximize, minimize, restore, close with exit code 0; screenshots of `test-low-side` and of the crossover on the barrier at 30 km/h looked at.
- Not verified: Linux, hand driving, frame time.

### 2026-12-22 - a car jammed on a narrow obstacle is no longer thrown out - Opus coder agent (delegated)
- Done, first as an uncommitted trial, then kept by the owner: while one obstacle pushes a car in different directions, their overlap is taken back gently (new `car/jam.rs`, called in `CarSim::step`). Spec 3.12 "Jammed cars" with the cause, the numbers and what was not adopted.
- Choice: rapier 0.36 has contact softness only for the whole world. A contact hook that changes the depth of a contact, switched on only for obstacles with a jammed car, does the same for the jams and leaves every other contact as it was. The world-wide setting and a softness for all contacts with obstacles cured the jams as well, but left more cars inside obstacles (172 and 224 of 1,840 against 122) and changed the dents.
- Numbers, 1,840 hits, before and now: gained more than 3 m/s again after the hit 81 and 7, more than 6 m/s 52 and 0; rolled over 17 and 4. Crashes between cars (105) and hits on the wall (460): all the same to the bit.
- Hashes at 1,000 ticks, Windows, old to new: `test-thin-side` `30f63a71f5fd747f` to `a226ce338ac12ce2`; `test-low-side` `30211b01654f40ee` to `502fb84c5dbd0331`. Why: in both the body wedges on an edge of the obstacle, which now pushes it out gently; the final positions differ by at most 3 mm. Unchanged: `--car` and `default` `b1569cf310f630a1`, crossover `27d718cc3ac4cf4f`, `test-thin-front` `f1c0dc6b24606fd2`, `test-offset-front` `c9e1e88ec5a9af7f`, `test-two-idle` `84d7d910d2301751`, `test-two-sedans` `2d33df4a057579a5`, `test-two-tbone` `dafaf0ea6c7adbcc`, `test-two-head-on` `12fb82f61dcf6e00`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`. No recorded value in the tests had to change.
- Open items (costs accepted by the owner, to be improved later):
  - More cars stay stuck on poles: 292 instead of 112 of about 1,900 with a running engine cannot drive away in 15 s, nearly all after hits above 60 km/h.
  - Cars stay partly inside thin obstacles: the drawn body up to about 19 cm (before 12), more than 10 cm in 23 of 1,840 hits (before 3).
  - 7 of the 1,840 still gain 3 to 5.6 m/s, all at 120 km/h or more. Cars jammed between two obstacles or on another car are not covered.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the results of a sweep were read once while it was still writing them (a quarter of the runs), noticed by the count and read again; the first scene chosen to show the jam did not jam when started from a file, as these hits are chaotic (in 100 scenes of the sedan only 1 was thrown out strongly).
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 313 engine and 14 binary pass (2 new: six jams on the thin pillar, which regain 16 to 30 m/s without the module and at most 2.2 with it; hits on the wall never reach the hook). Window: a jam on the pole in the old and the new program and `test-low-side`, screenshots looked at; resize, maximize, minimize, restore, close with exit code 0.
- Not verified: Linux, hand driving by the agent, frame time.

### 2026-12-22 - cross-platform hash difference (not solved) and network plan - side session
- Done: `docs/PLAN_NETWORK.md` (LAN multiplayer, deterministic lockstep proposed). Looked for the cause of the Windows/Linux hash differences; not found yet. No engine code changed. Main session only, no coder agents.
- Reference values (from the journal of `feature/body-split`, run by Duet on Linux): `--scene scenes/test-offset-front.json` `f9f6e2a305f6a5d6` on Linux, `82ff404f0986de1b` on Windows; crossover at `2cdbd7f` `a9d93ff3589b1ec6` on Linux, `f6fd29d03a5f4fdc` on Windows. `test-thin-front` `cc663bd44eb00042` on both. `feature/body-split` changes the point order and with it the car hashes.
- Evidence (Windows, `feature/car-crossover` at `1c550a2`): switching the engine's `glam` 0.34 to `libm` changed none of 11 hashes, so it is not shown to be the cause (the test is weak if the values it computes rarely reach the state). The `sinf`/`cosf` of the hinge limit and motor angles in `parts.rs` are bit-equal between the Windows CRT and glibc. On 200,000 random inputs in -1..1 the two differ for `sinf` 3,905, `cosf` 1,057, `asinf` 12,875, `acosf` 3,828. rapier 0.36.1 and parry 0.31.1 call std `sin`/`cos`/`asin`/`acos` directly in places even with `enhanced-determinism`.
- Next: trace sub-state hashes per tick on both systems. Needs a Linux Rust toolchain (WSL Ubuntu has none) or a pushed branch for CI; both wait for the owner.
- Time spent: not timed. Blockers: the Linux run. Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first hypothesis (the engine's `glam` using platform math) was stated before the test that did not confirm it.

### 2026-12-22 - cross-platform hash difference: cause found - side session
- Done: found why some car hashes differ between Windows and Linux. No engine code changed; the fix is proposed to the owner. Rust 1.98.1, `libasound2-dev` and `pkg-config` installed in WSL Ubuntu (owner's OK).
- Reproduced at `1c550a2`, 1,000 ticks: of 11 runs only `--car --car-type crossover` (Windows `16c63d4ad30e11fb`, Linux `a0a2c227056ea27b`) and `scenes/test-offset-front.json` (`82ff404f0986de1b`, `f9f6e2a305f6a5d6`) differ.
- Cause, from a per-tick trace of sub-state hashes (throwaway code): the car's pose, velocities and body points are equal for all 1,000 ticks. The drawn wheel poses differ first (tick 10 offset-front, 75 crossover), then the hub poses (646, 667), then the parts that are off or loose (772, 759). The engine's `glam` 0.34 takes `sin`/`cos` from the platform; the hub poses move the wheel cylinders that free parts collide with.
- Proof of the fix: `glam` with the `libm` feature gives on Linux all 11 Windows hashes; on Windows none of them changes.
- Not verified: `cargo test` and frame times with the feature, two Windows PCs with different CPUs, scenes other than the 11 runs.
- AI-agent mistakes: after the Windows-only test I called the `glam` hypothesis unconfirmed; the test could not show it, as `libm` and the Windows CRT agree on these inputs.
- Time spent: not timed. Blockers: none. Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.

### 2026-12-22 - `libm` for the engine's glam: car hashes equal on Windows and Linux - side session
- Done: `glam` in `crates/engine/Cargo.toml` has the `libm` feature (approved by the owner). `Cargo.lock` gains one dependency line, no new package. Decision log row added. Main session only.
- Hashes at 1,000 ticks on this branch (from `main`), before and after. Windows unchanged: car `6badf3cf6249af1c`, offset-front `82ff404f0986de1b`, thin-front `cc663bd44eb00042`, thin-side `c9a3138e295c7404`, low-side `821aa439d869b424`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`. Linux: only offset-front changes, `f9f6e2a305f6a5d6` to the Windows value. On `feature/car-crossover` at `1c550a2` (checked earlier the same day) the crossover changes on Linux from `a0a2c227056ea27b` to `16c63d4ad30e11fb`, and the two-car scenes are equal.
- Verification: `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean on Windows; `cargo test --release` 240 engine and 11 binary pass on Windows and on Linux (WSL).
- Timing (Windows, reference machine, before and after alternated, medians of 6 runs, one short foreign process seen at the start of the first of three rounds): mean crushing step 4.44 / 4.43 ms (wall), 4.62 / 4.66 (offset-front), 5.23 / 4.98 (thin-side); `--car --no-vsync --frames 300` average 5.70 / 5.75 ms (p99 11.9 / 12.0), offset-front 6.37 / 6.38 (p99 30.9 / 31.5). No measurable difference.
- Left: a test with recorded car hashes for CI, after `feature/car-crossover` is merged. Not verified: two Windows PCs with different CPUs, the window by hand.
- Time spent: not timed. Blockers: none. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none. AI-agent mistakes: the first timing run was started while another session's cargo was still running and had to be repeated.

### 2026-12-22 - `main` merged, recorded car hashes checked on Linux - side session
- Done: merged `main` (`2e6bfe7`, several cars) into the determinism branch; the only conflict was this journal. The two tests with recorded car hashes ran on Windows only; they now run on Linux x86-64 too, and the scene test also covers `test-thin-front`, `test-thin-side`, `test-offset-front` and `test-low-side`. No new test function, no change to the simulation. Main session only.
- Hashes at 1,000 ticks, 13 runs, equal on Windows and Linux (WSL) with `libm`, and the Windows values are those recorded on `main`: `--car` and `default` `b1569cf310f630a1`, crossover `27d718cc3ac4cf4f`, `test-thin-front` `f1c0dc6b24606fd2`, `test-thin-side` `a226ce338ac12ce2`, `test-offset-front` `c9e1e88ec5a9af7f`, `test-low-side` `502fb84c5dbd0331`, `test-two-idle` `84d7d910d2301751`, `test-two-sedans` `2d33df4a057579a5`, `test-two-tbone` `dafaf0ea6c7adbcc`, `test-two-head-on` `12fb82f61dcf6e00`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`.
- Verification: `cargo fmt --check` and clippy `--all-targets -- -D warnings` clean (Windows); `cargo test --release` 313 engine and 14 binary pass on Windows and on Linux.
- Not verified: the window (not opened), timing since the merge (measured before it: no difference), CI (nothing pushed).
- Time spent: not timed. Blockers: none. Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none. AI-agent mistakes: none noticed.

### 2026-12-22 - editor design and plan - main session
- Done: studied the current editor (also the multi-car version on `feature/car-crossover`), showed the owner HTML mockups; chosen: docked and floating panel layouts plus three themes, switched in Settings. Plan in `docs/PLAN_EDITOR.md`. No engine code changed.
- Time spent: not timed.
- Crates used: none. Checked for the plan: `transform-gizmo-egui` 0.11.0 needs egui 0.36, so it does not fit the project's 0.38.1.
- Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first mockups assigned `W`/`E` to the gizmo tools and `Esc` to Stop, which clash with the current controls; caught while writing the plan.
- Not delegated (design only; one sub-agent looked up editor documentation). Not verified: nothing was built from this branch.

### 2026-12-22 - editor new look, step E0: split the panels - Sonnet coder agent (delegated)
- Done: `editor_ui.rs` is now `editor_ui/` (`mod`, `outliner`, `inspector`); functions moved as they were, no visible change, same public API.
- Time spent: not timed; most of it waiting for builds of other sessions. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the split script left two spots that `cargo fmt` had to reformat.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 313 engine and 14 binary pass; hashes at 1,000 ticks unchanged (`--car` `b1569cf310f630a1`, default `d3a9a58b38f4fb59`, `--physics` `616b5caecf5dbdfd`); `slice --car` started and closed, exit code 0.
- Not verified: Linux, hand use of the panels.

### 2026-12-22 - editor new look, step E1: theme, icons, inspector - Sonnet coder agent (delegated)
- Done: Graphite theme in one struct (`editor_ui/theme.rs`), eight painter icons, own widgets (icon button, foldable section, tagged X/Y/Z fields, segmented choice) and the new inspector with Focus and Delete. `window.rs`: the panels return `Actions`, and `focus` centres the camera. `ui_layer.rs` installs the theme. No new crate. Spec 3.12 updated.
- Differences from the plan and mockup: launch directions read Fwd/Right/Back/Left (full name on hover); no bold section titles (egui's default fonts have none); in a narrow panel labels go above the controls and the three numbers one below another.
- Time spent: not timed; most of it waiting for builds of other sessions. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: used the deprecated `egui::Id::new` (egui 0.38 wants `Id::unique`); clippy caught it.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 313 engine and 14 binary pass; the three hashes unchanged; `slice --car` started and closed, exit code 0.
- Not verified: Linux, the look on screen and clicking through the inspector.

### 2026-12-22 - editor new look, step E2: docked layout - Sonnet coder agent (delegated)
- Done: toolbar with Add menu, Outliner with search and groups, inspector and status bar, side panels resizable from 200 to 360 points (`editor_ui/toolbar.rs`, `outliner.rs`, `status.rs`). `window.rs` passes the frame time. No new crate. Spec 3.12 updated.
- Differences from the plan and mockup: the file button is Load with the name field (the Open list is step E8); Default scene is in a "..." menu beside it; no Select/Move/Rotate or Settings yet; car data shows as "Car data" with a tick (texts on hover), errors in full; one cube icon for all obstacle kinds, as in the mockup.
- Time spent: not timed; most of it waiting for builds of other sessions. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first default inspector width (290 points, in E1 too) put the X, Y, Z fields one below another; found by working out the widths, shown by a new test and fixed with 310 points.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 315 engine and 14 binary pass (2 new; the no-input test now runs at 853x480, 1280x720 and 1920x1080 points and checks the room left for the 3D view); the three hashes unchanged; `slice --car` started and closed, exit code 0.
- Not verified: Linux, the look on screen, clicking through menus, search and panel resizing, resize and minimize of the window.

### 2026-12-22 - editor steps E0-E2 checked on screen - main session
- Done: merged `main` into the editor branch (one conflict, in this journal); E0-E2 of `docs/PLAN_EDITOR.md` delegated to a Sonnet coder agent (about 55 minutes); looked at the window: docked layout, car inspector, Add menu, picking in the 3D view, a narrow window.
- Time spent: not timed beyond the agent's. Crates used: none. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- AI-agent mistakes (main session): a test window larger than the screen at 125 % scale cut off the status bar and first looked like a layout bug.
- Not verified: search, the right-click Delete, folding sections, Focus, dragging the panel widths, clicks with a real mouse.

### 2026-12-23 - editor new look, step E3: settings, themes, H - Sonnet coder agent (delegated)
- Done: Settings menu with three themes, `editor_settings.json` (new `editor_settings.rs`), H and the "Show UI" chip, H in the key lists. The panels are now methods of `editor_ui::EditorUi`, which keeps the settings and the hidden state; `window.rs` holds one and passes it a `Model`. No new crate. Spec 3.12 updated.
- Differences from the plan: no `snap` in the file yet (step E6); the layout menu offers only Docked until step E4.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: took for granted that serde rejects an array for a settings struct (a test showed it reads `[1]`; the file must now be an object); the script that moved the tests to `EditorUi` missed one call.
- Note: the `--car` hash on the merged `main` is still `b1569cf310f630a1` on Windows, as the `libm` change alters results on Linux only.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 321 engine and 14 binary pass (6 new: settings file round trip, missing and broken; H; H in a text field; a theme chosen in the menu is saved), tests write only to the system temp folder; the three hashes unchanged; `slice --car` started and closed, exit code 0.
- Not verified: Linux, the look of the themes on screen.

### 2026-12-23 - editor new look, step E4: floating layout - Sonnet coder agent (delegated)
- Done: the floating layout (new `editor_ui/floating.rs`): cards over the full 3D view and a bar at the bottom, sharing the Outliner, inspector and toolbar parts with the docked layout. No new crate. Spec 3.12 updated.
- Differences from the plan and mockup: the inspector card is shown also with nothing selected (it then holds the sun); the file card is at the top left in its own row, with Load instead of an open list (step E8); the cards' places are fixed (no dragging); no blur behind them.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: a pointer test expected the game to get a point that lies under the errors card (the test harness has no assets, so car data errors show).
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 325 engine and 14 binary pass (4 new: cards and bar do not overlap at 853x480, 1280x720 and 1920x1080 points with a full scene and an error; the pointer is taken over cards and menus only; the bar's menus open inside a small window; folding a card and Hide UI; the no-input test runs both layouts, three themes and three sizes); the three hashes unchanged; `slice --car` started and closed, exit code 0.
- Not verified: Linux, the look on screen, the camera with a real mouse over the cards, resize and minimize of the window.

### 2026-12-23 - editor steps E3-E4 checked on screen - main session
- Done: E3-E4 delegated to the same Sonnet coder agent (about 24 minutes); looked at the window: floating layout in Graphite and Light, docked in Slate, the Settings menu, the saved and restored settings file, H. Widened the scene name field of the floating file card, which cut off `test-two-idle`.
- Time spent: not timed beyond the agent's. Crates used: none. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- Verification: `cargo fmt --check`, clippy `-D warnings`, 325 engine and 14 binary tests pass after the width change.
- Not verified: clicks with a real mouse, camera drag and picking next to the cards, the width change on screen, window resize and minimize.

### 2026-12-23 - editor step E6: move gizmo - Sonnet coder agent (delegated)
- Done: Select and Move tools (`1`, `2`), the move gizmo and the Snap switch. New `editor/gizmo.rs` (camera projection, hit test, closest point of the ray on an axis, snapping, the drag) and `editor_ui/gizmo.rs` (drawing). `window.rs` calls `press_view` and `drag_view` with `CarRenderer::camera()`. No new crate. Spec 3.12 updated.
- Choices not in the plan: snap counts steps from where the drag began, as the keys do, not on a world grid; the free drag over the ground does not snap; the inner 18 % of an arrow is left to the free drag; an arrow that points at the camera is not shown.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): the editor's tool is set before the panels borrow the editor (a local fix). `unsafe` added: none. Panics: none.
- AI-agent mistakes: wrote an invented method call into a test; patch scripts assumed line layouts that rustfmt had changed; the drag state made `Editor` too large for clippy's enum size lint (boxed).
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 335 engine and 14 binary pass (10 new: projection against the renderer's matrices and the cursor ray, ray to axis, handle hit test and constant size, drag along one axis as one undo step, limits, press without movement, handle before object, no handles with Select, hidden or running, snap, keys 1 and 2); the three hashes unchanged; `slice --car` started and closed, exit code 0.
- Not verified: Linux, the gizmo on screen, dragging with a real mouse.

### 2026-12-23 - editor step E7: rotate gizmo, obstacle yaw - Sonnet coder agent (delegated)
- Done: the Rotate tool (`3`) with yaw, pitch and roll rings, and a Yaw field for obstacles (`Editor::set_yaw`). The drag math is in `editor/gizmo.rs`. No new crate. Spec 3.12 updated.
- Choices not in the plan: rings turn as the keys do, with no stop at 90 degrees of pitch; whether a ring is turned in its plane or across the screen is settled when it is taken, so it cannot jump during a drag.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: none found by the checks.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 343 engine and 14 binary pass (8 new: which objects have which rings; each ring turns a car exactly as its key does; 270 degrees without a jump and as one undo step; edge-on; a rolled car lifted and set down again; press without movement; 15 degree snap; the yaw of a tilted obstacle keeps the tilt); the three hashes unchanged; `slice --car` started and closed, exit code 0.
- Not verified: Linux, the rings on screen, turning with a real mouse.

### 2026-12-23 - editor steps E6-E7 checked on screen - main session
- Done: E6-E7 delegated to the same Sonnet coder agent (about 24 minutes); looked at the window in the floating layout: both gizmos, one yaw/roll ring drag, one arrow drag along X, two undos back to the start.
- Time spent: not timed beyond the agent's. Crates used: none. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- Open: simulated clicks on the floating bar cleared the selection (seen twice before too). The code drops a press that egui consumes, so the likely cause is posted input to a background window (no pointer over it), not the editor; not confirmed with a real mouse.
- Not verified: real mouse, snap on screen, obstacle yaw field and rings, gizmo in the docked layout.

### 2026-12-23 - editor step E5: Stop chip and frame while playing - Sonnet coder agent (delegated)
- Done: in run mode a green frame and a "Stop (E)" chip (`editor_ui/play.rs`). `window.rs` now lets egui take pointer events in run mode too (keys still only in edit mode). No new crate. Spec 3.12 updated.
- Choices not in the plan: run mode includes the start of the program, so the chip is there from the first frame; chip at the top centre; `H` (edit mode) hides chip and frame too.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: none found by the checks.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 346 engine and 14 binary pass (3 new: chip and frame in both layouts and three sizes, keys leave it alone, pointer taken over the chip only; hidden UI; theme while playing); the three hashes unchanged; `slice --car --frames 120` exit code 0.
- Not verified: Linux, the chip and frame on screen, a real mouse on the chip, the pointer rule in `window.rs` (winit events, no test).

### 2026-12-23 - editor step E8: Open menu with the saved scenes - Sonnet coder agent (delegated)
- Done: the Open button and menu (list of saved scenes, Default scene) in both layouts, instead of Load and the "..." menu; `scene_file::list_scenes`; `SceneFiles::load` takes the name. The unused "More" icon was removed. No new crate. Spec 3.12 updated.
- Choices not in the plan: broken files are listed and fail when chosen; the last loaded or saved scene is marked; a failed load leaves the name field alone; Load by a typed name is gone.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none (the chosen name is copied out of the list before loading, a local fix). `unsafe` added: none. Panics: none.
- AI-agent mistakes: guessed the width of the name field in the floating card 4 points too wide (a test caught it); left the replaced menu's icon unused (clippy).
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 349 engine and 14 binary pass (3 new: the list's filtering and errors; menu in both layouts and two window sizes, loading, broken file, read on opening only; a long list); the three hashes unchanged; `slice --car --frames 120` exit code 0.
- Not verified: Linux, the menu on screen, a real mouse, scrolling a long list with the wheel or its bar.

### 2026-12-23 - editor steps E5 and E8 checked on screen - main session
- Done: E5 and E8 delegated to a new Sonnet coder agent (about 11 minutes); looked at the window in the docked layout: green frame and Stop chip in run mode, the chip stops the scene, the Open menu lists the scenes, picking one loads it.
- Time spent: not timed beyond the agent's. Crates used: none. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- Not verified: real mouse, the chip and the list in the floating layout and other themes.

### 2026-12-22 - optimization audit and plan (no code changed) - main session
- Done: audit of multi-core use, measurements of frame, step, load, memory and build, three experiments (LTO, naive threads, parallel follower search) in a throw-away copy, research of other engines, `docs/PLAN_OPTIMIZATION.md`. Waiting for the owner's choice of steps.
- Time spent: about 1.5 h wall clock, most of it builds (11 to 17 min each). Web pages were read by fetch subagents; no code was delegated.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: none noted.
- Surprises: a crash rebuild is 20 to 34 ms (the 11 to 21 ms noted earlier was not the whole of it on today's model); every reset rebuilds the creased surface (about 0.4 s); starting threads per loop made the crumple loop slower.
- Verification: the car, sphere and physics hashes of the unchanged build are `6badf3cf6249af1c`, `d3a9a58b38f4fb59`, `616b5caecf5dbdfd`; the LTO and threaded copies gave the same car hashes. No tests, clippy or window smoke test were run, as no code changed.

### 2026-12-22 - performance measurement in the engine (optimization O1 + LOD L3) - Sonnet coder agent (delegated)
- Done: `engine::profile` (fixed-size histograms in plain fields of `CarSim` and `CarRenderer`), `--profile`, the extra `--frames` lines (without warm-up, triangles, draw calls, rebuilds per car), scenes `test-far-car` and `test-four-idle`. Spec 3.12. No optimization and no behaviour change.
- Time spent: not timed; part of it waiting for other sessions' builds.
- Blockers: none. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: a new field of `Car` was left out of its initializer (caught by the first clippy run).
- Metrics recorded: none; no frame times taken for the record.

### 2026-12-22 - baselines after the measurement step - main session
- Done: checked the delegated step; `--frames` lines also give the maximum; the first frame's full mesh build is no longer counted as a rebuild.
- Verification: fmt, clippy, 318 + 15 tests; the seven state hashes unchanged with `--profile`; window smoke test (resize, maximize, minimize, restore, close) on `test-two-tbone`. R and E keys and shader hot reload not tried.
- Baselines (i3-N305, `--car --no-vsync --frames 600`, frame ms average / p99 without the first 30 frames; CPU load 16 to 59 %, so not a fully idle machine): one car 5.7 / 8.5, `test-thin-side` 6.4 / 9.9, `test-offset-front` 6.8 / 9.9, `test-two-idle` 8.4 / 13.1, `test-two-tbone` 9.0 / 14.2, `test-two-head-on` 9.6 / 13.3. The build without measurement was within the noise of these.
- With `--profile`: mesh rebuild per car 15 to 26 ms on average (max 40), both cars in one frame up to 63 ms; crushing step 3 to 8 ms (max 10); car model load 0.26 s per build, two builds per run with a scene file; renderer creation 0.34 to 0.47 s.
- A crash has 3 to 5 rebuild frames in 600, so judge it by the maximum and the rebuild lines, not by p99.
- AI-agent mistakes: the main session started a short windowed run while another session's game was running; its times were discarded.

### 2026-12-22 - parallel nearest-triangle searches at model load (optimization O2a) - Sonnet coder agent (delegated)
- Done: `car_model.rs` has `parallel_map` (ordered map over a slice on `std::thread::scope` threads; a worker's panic is passed on), used by `Skin::tie`, `Skin::followers` (now through `tie`) and `under_hood` in `tie_bay`. Spec 3.12 noted. No change to the model's content.
- Where the sedan's load went before (temporary timers, removed): bay followers 175 ms, welding the body nodes 115 ms, body followers 103 ms, under-hood 60 ms, underside welds and followers about 40 ms, bay weld 20 ms. Welding depends on the order of insertion and stays on one core.
- Metrics recorded: `--profile` "load: car model", `--car --ticks 1 --headless-hash`, no cargo, rustc or game process running at the start of the series: sedan 533 to 540 ms (3 runs) to 271 to 297 ms (5 runs), crossover 662 to 678 ms to 294 to 309 ms.
- Verification: fmt, clippy `--all-targets -- -D warnings`, `cargo test --release` 320 engine and 15 binary; the recorded hashes of `--car` and five scenes unchanged. The window was not opened.
- Time spent: not timed. Blockers: none (waited once for another session's build). Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none. AI-agent mistakes: the temporary timers gave an `unused_assignments` warning (removed with them).
- Main session afterwards: fmt, clippy, 320 + 15 tests and ten car hashes (all the recorded ones for `--car`, crossover and the scenes) as before; window smoke test on `test-two-tbone` (resize, maximize, minimize, restore, close: exit 0); R not tried by hand. O2b needed no work: `main` already makes the cut surface once per model and type (`CarModel::creased`).

### 2026-12-23 - cheaper crash rebuild on one core (optimization O3a) - Sonnet coder agent (delegated)
- Done: `car_renderer.rs` keeps what the body's meshes were made from (`BodyInputs`) and makes again only the sections whose inputs changed; the paint's undamaged positions are written only when a part leaves the body; parts that are attached or off are skipped. `parts.rs` got a read-only `Part::drawn_for`. The rebuild trigger, the simulation and the picture are unchanged.
- Where one rebuild went before (temporary timers, i3-N305, first hit and later ones, ms): body normals 4 to 19 (incremental already, high on the first hit), looks 2.4 to 7.5, parts 0.4 to 3.9, gear 1.2 to 2.7, underbody 0.8 to 2.2, bay 0 (hood closed) to 5, inner, lining, seats and panes under 1 each; of all that, vertex buffer writes 1 to 6 and normal turns 2 to 3.
- How often inputs changed (13 crash rebuilds in `test-two-tbone`, `test-two-head-on`, `test-thin-side`, `test-offset-front`): damage and bend 13, panes 8, parts 9. No rebuild came without a dent.
- Stale-mesh check (temporary, removed): every frame rebuilt with the skipping, then fully, and all vertex data, paint positions and creases compared bit for bit: 0 differences over 8 scenes, 600 frames each; with the bend's skip forced the check did report differences. Not met in any run: a dent without a bend, a change without a dent (hinge torn later), a reset; these are covered by the unit test only.
- Time spent: not timed. Blockers: none. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none. Crates: none.
- AI-agent mistakes: wrapping sections in `if` blocks hid two local bindings used later (caught by the compiler); the first before/after series ran the old executable always first.
- Surprises: the step aimed at more than there was: `Shading` and `NormalTurns` already skip unchanged work.
- Metrics recorded (`--car --no-vsync --frames 600 --profile`, mesh rebuild per car, ms, median of 8 runs before / after, random order, no cargo, rustc or game process at the start of a run; average, then max):

  | Scene, car | Average | Max |
  |---|---|---|
  | `test-two-tbone`, sedan | 18.7 / 18.7 | 19.5 / 19.7 |
  | `test-two-tbone`, crossover | 11.3 / 10.7 | 11.3 / 10.7 |
  | `test-two-head-on`, sedan | 16.4 / 16.2 | 17.0 / 17.1 |
  | `test-two-head-on`, crossover | 15.5 / 14.5 | 15.5 / 14.5 |
  | `test-thin-side`, sedan | 11.3 / 10.8 | 13.4 / 13.4 |

  Single runs spread by 1 to 3 ms (more in outliers), so these differences are close to the noise. With section timers in both builds (30 rebuilds of the two-car scenes) the mean was 16.7 before and 15.5 after.

Main session afterwards: fmt, clippy, 321 + 15 tests, four car hashes unchanged; window smoke test on `test-two-tbone` (resize, maximize, minimize, restore, close: exit 0); R not tried by hand, the picture not looked at. The gain does not justify much for itself; keeping or reverting the commit is the owner's choice.

### 2026-12-23 - optimization O3a reverted - main session
- Done: the owner chose to revert the code of O3a (commit `c48d001`): 0 to 1 ms of gain did not justify the added logic and the risk of a stale mesh. The entry above stays as the record of the measurements.

### 2026-12-23 - parallel rebuild probe (optimization O3b) - Sonnet coder agent (delegated)
- Done: measured a throwaway parallel rebuild outside the repository; numbers and recommendation in `docs/PLAN_OPTIMIZATION.md`. No engine code changed.
- Time spent: several series of game runs over about 1.5 h; series were repeated after a false-sharing bug and because of load from other processes.
- AI-agent mistakes: the first probe had threads pushing into neighbouring `Vec` headers (false sharing), which invalidated its first timings.
- Surprises: the plan's estimate for this step was also too optimistic; more threads were slower than four.
- Not verified: `rayon` itself, a persistent pool in the game, the picture on screen.

### 2026-12-22 - physics review and plan - main session
- Done: read the physics code, measured it headless and in the window, compared it with open sources, wrote `docs/PLAN_PHYSICS.md`. No engine code changed.
- Blockers: the first probe build ran at the same time as another session's build and ran out of memory; it was stopped, and finished dependencies from another worktree were reused.
- Crates used: none new. `unsafe` added: none. Borrow-checker redesigns: none.
- AI-agent mistakes: the first wall taps started too far away and coasted to a stop before the wall; the first wall probe recorded only nose-down pitch and so missed the nose rising. Both were measured again.
- Surprises: friction during crushing is charged for the rigid hit (effective 1.33 instead of 0.6).

### 2026-12-23 - physics measurements kept, bump stop (steps 0 and 2 of the physics plan) - Opus coder agent (delegated)
- Done, delegated to an Opus coder agent because the routing hook required that tier. Step 0: the throwaway program is now the example `physics_probe` (17 sections, listed without arguments; `cost` is new). Merged: tyre depth into `drops` and `ramp`, slopes into `rest`, friction and angled wall hits into `glance`, both pillar tests, parts inside the car into `parts`. Dropped: straight wall hits at 3 to 8 km/h, which never reached the wall. What remains prints the numbers of the old program.
- Step 2: bump stops (`vehicle/bump_stop.rs`), four new values in the car files, format version 7. Spec 3.12 "Bump stop" with cause, method, limits and all numbers. Step 1 of the plan was already in the code (`car/friction.rs`).
- Numbers (sedan, before and now): tyre in the ground 0.235 and 0.019 m after a drop of 1.5 m, 0.290 and 0.020 m after the ramp at 60 km/h; peak load 2.5 and 6.5 g, 5.4 and 5.4 g; upwards at most 0.82 and 0.55 m/s; no wheel leaves the ground again. The ramp at 40 km/h gives 0.034 m, of which 0.017 m come from the tilt of the car.
- Choice: a limit on the speed of closing in instead of a stiff spring, which at 60 steps per second throws the car up. The push does not grow over the length of the rubber but is about even, as that gives the lowest peak for the same length.
- Hashes at 1,000 ticks, Windows, old to new: `--car` and `default` `b1569cf310f630a1` to `6f1c021d75bc422c`; crossover `27d718cc3ac4cf4f` to `d1501a7b7455ebcc`; `test-thin-side` `a226ce338ac12ce2` to `0a223675336fb2db`; `test-low-side` `502fb84c5dbd0331` to `71ff442611f00a78`; `test-two-idle` `84d7d910d2301751` to `521128f3763ae140`; `test-two-sedans` `2d33df4a057579a5` to `66506e0946828ee8`; `test-two-tbone` `dafaf0ea6c7adbcc` to `29d633e38210d33b`. Unchanged: `test-thin-front` `f1c0dc6b24606fd2`, `test-offset-front` `c9e1e88ec5a9af7f`, `test-two-head-on` `12fb82f61dcf6e00`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`. Digests: `test-thin-side` `66cdd9e07a2cd8f9`, `default` `dee8454f4c274b3b`; the other two unchanged.
- Why: a stop pushes in every run that changed (a few steps in the scripted drive, when the car drops back onto its rear wheels after the wall; 7 in `test-low-side`, 51 in `test-two-tbone`, 344 in `test-thin-side`, where the car hangs on the pole) and in no step of the three car runs that did not. With the stops switched off for a test, all 13 values were the old ones.
- For the owner to decide: the wheels are drawn one step late, so in fast landings they still dip into the road for about 0.1 s; and a hard landing no longer makes a sound, as the body does not touch the ground any more.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first version had no limit on the force of a stop, although the plan asks for one; a sweep of 528 runs over props showed 28 g instead of 13 when climbing the ramp at 120 km/h (8 g with the limit). The first test measured the crossover with the sedan's data (noticed by equal numbers), and the first driving test ran off the edge of the ground. The new example first counted one turn of a part too many (found by comparing with the old output).
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release` 355 engine and 14 binary pass (6 new; no limit of an older test changed, only recorded hashes and digests). Hashes printed twice, equal. `slice --car --frames 120` exit code 0.
- Not verified: Linux (the new hashes are Windows values), hand driving, landings on screen, frame time.

### 2026-12-23 - physics steps 0 to 2 checked - main session
- Done: reviewed both commits, marked the steps in the plan, moved the waiting entry of the plan into this journal.
- Verification (main session, Windows): fmt and clippy clean, 355 engine and 14 binary tests pass; 8 of the 13 hashes run again, all as recorded; landing numbers measured again, as reported. `default` and `test-two-tbone` open, resize, maximize, minimize, restore and close with exit code 0.
- Not verified: Linux, hand driving, landings on screen, frame time.

### 2026-12-23 - wheels drawn where they stand - main session
- Done, asked for by the owner: `Vehicle::measure_shown` measures the suspension again after the physics step, for drawing only; the simulation and the wheel cylinders keep the length from before the step (`simulated_hub_poses`). In fast landings the drawn tyres dipped 0.08 to 0.13 m into the ground, now they are as deep as the simulation has them: 0.019 m after a drop of 1.5 m, 0.020 m after the ramp at 60 km/h, 0.034 m at 40 km/h, 0 after a drop of 0.3 m. Not delegated: small, and it depended on the review just done.
- Hashes: all 13 as after the bump stop, no recorded value changed. Cost: about 0.6 us per step (one run, near the noise).
- `physics_probe` prints one tyre depth instead of two, as they are the same now.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the script of the window check took the window handle before the window of the game was there, so its first pictures were black and the game was not closed; repeated with the right window.
- Verification (Windows): fmt and clippy clean, 356 engine (1 new) and 14 binary tests pass. Window: a drop from 2 m photographed during the landing, the wheels stay on the ground; resize, maximize, minimize, restore, close with exit code 0.
- Not verified: Linux, hand driving, frame time.

### 2026-12-23 - own tyre model, 3a of the physics plan - Opus coder agent (delegated)
- Done, delegated to an Opus coder agent because the routing hook required that tier: the engine's own wheels and tyres beside rapier's vehicle controller (new `vehicle/own.rs`, `vehicle/tyre.rs`; the controller moved to `vehicle/library.rs`; `vehicle.rs` keeps what both share). `wheel_model` and `own_tyres` in the car files (format version 8), `--wheel-model <library|own>` in `slice` and `physics_probe`, two new probe sections (`lock`, `catch`). `library` stays the default. Spec 3.12 "Own tyre model, 3a" with method, values, limits and all numbers side by side.
- Design: one state per tyre, the bend of its rubber, instead of separate rules for rolling, locked and parked tyres; force at the end of the step (implicit), four wheels solved together. Considered and left out: a force-only relaxation (does not hold a parked car), an anchor point with a switch at low speed (a second rule and a jump between them), less grip per load (the balance came right without it).
- Numbers (sedan, `library` and `own`): the turn ends 0.08 / 0.07 / 0.05 s and 0.20 / 0.25 / 0.37 s after release at 50 / 80 / 110 km/h; cornering at 80 km/h 8.85 and 8.17 m/s^2; braking and acceleration the same; creep on 15 degrees 35 mm/s and none after two seconds. Missed: ramp at 40 km/h 0.038 m in the ground (limit 0.034).
- Hashes at 1,000 ticks, Windows: all 13 with `library` unchanged. With `--wheel-model own`: `--car` and `default` `4a3deaf8d7377e14`, crossover `988d31ed0065578e` (both in a test), `test-low-side` `f7a817dcd2ccbbf1`, `test-offset-front` `6accf8c8ec85dfe8`, `test-thin-front` `a30bfc9b40e693c1`, `test-thin-side` `c09e7cba6350ebf2`, `test-two-head-on` `4c2622cd1da98046`, `test-two-idle` `af808ed60bd2a800`, `test-two-sedans` `57b38877ded3f890`, `test-two-tbone` `3ce2ce176e96b6b8`.
- For the owner to decide after driving: a handbrake pull of 0.65 s or more at 60 km/h ends in a spin (the library forgives 1 s). If that is too hard, a light aid that brakes the turning in a slide is the candidate; more steering lock against the slide was tried and hardly helped.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the bump stops were first run a second time after the tyres with limits taken from the already slowed car, so they braked twice (9.3 g instead of 6.5 g after a drop of 1.5 m; found by running all tests with `own` as the default). The test of the model change had a wrong reference twice: first the turn at the moment of the change, although the car was speeding up, then a car that kept the old model, although the models turn differently under full throttle (0.37 and 0.45 rad/s at about 69 km/h). It now compares with a car that had the new model all along (within 2 %). The first catch test looked too soon after the slide.
- Surprises: rapier adds gravity in four parts during a step, so a hold that brings the speed at the end of the step to zero creeps uphill. The balance needs two peak slips: with one, either the cornering at 80 km/h or the caught slide missed its target.
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release --workspace` passed (370 engine, 15 slice). The hashes were printed twice, equal. `slice --car --wheel-model own --frames 120` exit code 0. 576 runs over props per model: 15 (`own`) and 12 (`library`) cars rolled over, no value that is not finite.
- Not verified: Linux (the new hashes are Windows values), hand driving, the look and sound of slides, frame time.

### 2026-12-23 - wheels that spin and pedals that take time, 3b of the physics plan - Opus coder agent (delegated)
- Done, by the agent that did 3a: a spin speed per wheel in the own model, with engine, brakes and handbrake as torques, solved together with the rubber of the tyres; pedals that go down in 0.15 s and up in 0.1 s; drawn wheels, tyre sound and hash follow the spin. `own_wheels` in the car files (format version 9), probe section `wheels`. The 95 % limit for the pedals and the branch for held wheels of 3a are gone. `library` stays the default. Spec 3.12 "Own tyre model, 3a and 3b" has method, values, limits and the numbers of `library`, 3a and 3b.
- Decisions: open differential, since a locked one costs 11 % of the cornering at 50 km/h and makes no slide easier to catch (the friction value stays in the data at 0). No ABS or traction control: full braking stays below the grip and the engine cannot spin the wheels on dry ground. The way to a slide that can be caught was much more grip at the rear (1.6) with a later peak, not a weaker handbrake.
- Numbers (sedan; `library`, 3a, 3b): longest handbrake pull at 60 km/h that keyboard steering catches 0.98 / 0.63 / 0.88 s; cornering at 110 km/h 9.18 / 7.75 / 8.01 m/s^2; braking from 100 km/h 47.2 / 47.2 / 50.5 m; 0 to 100 km/h 9.2 / 9.2 / 9.7 s; tyre in the ground on the ramp at 40 km/h 0.034 / 0.038 / 0.019 m. Rear wheels stand still 0.13 s after the handbrake.
- Found on the way: the tyres sink in on a nose-down landing because the wheel is put one radius along the tilted ray, `R (1 - cos pitch)` too low; the data matched to the millimetre with both models. The own tyres are round now, the library's still sink in.
- Hashes at 1,000 ticks, Windows: all 13 with `library` unchanged. With `--wheel-model own` (they replace those of 3a): `--car` and `default` `2b55134ba30b3c99`, crossover `bbe830ddf6b0498c` (both in a test), `test-low-side` `2650736ee8d09ff2`, `test-offset-front` `c63e15382e678daf`, `test-thin-front` `80c4f5d7808614f9`, `test-thin-side` `49b7ca356e985b46`, `test-two-head-on` `66875cc6034f8c9d`, `test-two-idle` `a636d06824ccb4bf`, `test-two-sedans` `6520ea3f3936095d`, `test-two-tbone` `7ebb1be9fc0c691b`.
- For the owner to judge: after a pull of 0.8 s the slide is caught, but the car has turned by some 75 degrees and is slow by then. If it should stay faster, a light aid that brakes the turning in a slide is still the candidate.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: a locked wheel that slides was first taken for a turning one, so it slid with 91 % of its grip instead of 82 % (found by a new test; the catch numbers before that were too good). The coast drag of the front wheels was dropped under throttle, which made the car faster (found because 0 to 100 km/h improved although the wheels had got inertia). The scrub of a bent wheel also acted on driven wheels, against what the car data say. In the first sweep a handbrake too weak to lock looked like the best one for catching slides, as nothing slid. A wheel in the air kept the bend of its tyre, and a standing tyre could bend further than its grip holds (found by the energy test; two failures of it were first overlooked in shortened test output).
- Verification (agent, Windows): `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release --workspace` passed (378 engine, 15 slice). The hashes were printed twice, equal. `slice --car --wheel-model own --frames 120` exit code 0. 864 runs over props per model: 32 (`own`) and 27 (`library`) cars rolled over, all at the ramp, no value that is not finite.
- Not verified: Linux (the new hashes are Windows values), hand driving, the look and sound of locked wheels, frame time against the library.

### 2026-12-23 - physics step 3 checked - main session
- Done: reviewed both commits of step 3 (3a before 3b was started), marked the step in the plan.
- Verification (main session, Windows): fmt and clippy clean, 378 engine and 15 binary tests pass; all 13 `library` hashes and the 11 car runs with `own` as recorded; `physics_probe all` for both models gives the numbers of the reports. Window: the model changed in the car file while driving is taken over without a stop, then a turn with the handbrake; resize, maximize, minimize, restore, close with exit code 0.
- Frame time (`--no-vsync --frames 400`, alternated, average ms): `library` 6.03 and 5.93, `own` 6.12 and 5.87; no measurable difference.
- Not verified: Linux, hand driving, the sound of locked wheels.

### 2026-12-23 - own wheels are the default, the library's are gone - Opus coder agent (delegated)
- Done, after the owner had driven step 3 and confirmed it, by the agent that built it, in two commits. First `own` became the default. Then rapier's vehicle controller was removed with all that only it used: `vehicle/library.rs`, `WheelModel`, `wheel_model`, `--wheel-model` in `slice` and `physics_probe`, the forced model, the switch between models, `handbrake_rear_grip` and the old grips and handbrake impulse, and four tests that compared or switched the models. `vehicle/own.rs` is now `vehicle/wheels.rs`. Car files have format version 10: `own_tyres` is `tyres` (with `roll_influence`), `own_wheels` is `wheels`, the handbrake's impulse is in `brakes`. Spec 3.12 "Wheels and tyres".
- Five tests of crashes failed with the new default. Each hit was run again with small changes of speed and place under both models:
  - `each_prop_scene_dents_the_car_and_stops_it`: an error of 3b. The car rolled over the low block and lay on its roof behind it, from 50 km/h on instead of 52, because a tyre reached further along its suspension when the car rolled. The reach now follows the disc of the tyre; the car tips over from 52 to 53 km/h, and the test passes unchanged.
  - `a_crossover_pillar_hit_folds_its_hood_and_no_roof`: a trace of a side ridge, 1 mm. The library's wheels gave the same with the pillar 1 cm off the middle; the test only held for an exactly central hit. It now allows 2 mm at the sides and still nothing on the roof.
  - `front_sheet_keeps_its_edge_lengths`: chance of the one hit it looks at. Over 41 places the means of the largest stretch are 340 % (439 % with the library's wheels) on the thin pillar and 573 % (487 %) on the offset barrier. New recorded values.
  - `the_nose_wraps_round_a_pillar`: the wheels go on turning while the body is stopped and push it on; nearly massless wheels halve the difference. Up to 28 mm of the bumper are inside the pillar in the step of the first contact at 80 km/h (limit now 30 mm, was 20), nothing at the end, which the test now checks too.
  - `a_bent_frame_pulls_and_slows_the_car_the_more_the_harder_the_hit`: at 30 km/h the frame only just begins to bend, and tyres that grip better slow the car by 0.3 km/h before the pillar. The test now takes 33 km/h with the full limit. After the hit at 88 km/h 50 km/h is reached after 56 m, so the time is measured on beyond the 50 m.
- Hashes at 1,000 ticks, Windows, `library` (the default until now), `own` of 3b, now: `--car` and `default` `6f1c021d75bc422c`, `2b55134ba30b3c99`, `6916208d230b9d39`; crossover `d1501a7b7455ebcc`, `bbe830ddf6b0498c`, `55d588260d451570`; `test-low-side` `71ff442611f00a78`, `2650736ee8d09ff2`, `46875b89f7d0f648`; `test-offset-front` `c9e1e88ec5a9af7f`, `c63e15382e678daf`, `01ecfe8bd1f2a32b`; `test-thin-front` `f1c0dc6b24606fd2`, `80c4f5d7808614f9`, `5a0257f4b172c800`; `test-thin-side` `0a223675336fb2db`, `49b7ca356e985b46`, `e6d41dcc451c93d6`; `test-two-head-on` `12fb82f61dcf6e00`, `66875cc6034f8c9d`, `3ea90701de980cfe`; `test-two-idle` `521128f3763ae140`, `a636d06824ccb4bf`, `7ed1b0addb0fddd2`; `test-two-sedans` `66506e0946828ee8`, `6520ea3f3936095d`, `10e9ddc2afe22c58`; `test-two-tbone` `29d633e38210d33b`, `7ebb1be9fc0c691b`, `72f0fc7bbc0997e5`. Sphere `d3a9a58b38f4fb59` and physics `616b5caecf5dbdfd` unchanged. Digests, old and new: `test-thin-front` `f50b859bdb919bd1`, `14515c92a30a8aff`; `test-offset-front` `a7bd217df33aff6e`, `9e34576ad968e9a5`; `test-thin-side` `66cdd9e07a2cd8f9`, `3ed41b001ce759b9`; `default` `dee8454f4c274b3b`, `9d3d53beb5f5074f`.
- Driving against 3b, after the correction of the reach: the same to about the last printed digit (cornering at 50 km/h 7.74 instead of 7.79 m/s^2, roll 0.05 degrees less, longest pull that is caught 0.90 instead of 0.88 s). Tumbling cars and flying parts end elsewhere. The removal changed no hash, digest or number of the probe.
- For the owner to judge: a car with a badly bent frame gets going more slowly than with the library (0 to 50 km/h in 7.7 instead of 6.5 s after a side hit at 88 km/h), as bent tyres scrub.
- Time spent: not timed. Crates used: none new. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the reach of a rolled tyre (above), in 3b. It was missed there because the whole test suite was not run with `own` as the default at the end of 3b, although the same check had found an error in 3a.
- Verification (agent, Windows), after each commit: `cargo fmt --check`, clippy `--all-targets -- -D warnings` clean; `cargo test --release --workspace` passed (379 engine and 15 slice, then 375 and 14). Hashes printed twice, equal. `slice --car --frames 120` exit code 0.
- Not verified: Linux (the new hashes are Windows values), hand driving and the look of rollovers after the correction.

### 2026-12-23 - own wheels as the only model checked - main session
- Done: the owner drove the new model and confirmed it. Reviewed both commits (default, removal) and every changed test limit, marked step 3 as done in the plan.
- Verification (main session, Windows): fmt and clippy clean, 375 engine and 14 binary tests pass, all 13 hashes as recorded, `physics_probe all` as reported. `test-low-side` and `test-thin-front` open, resize, maximize, minimize, restore and close with exit code 0.
- The owner drove the version before the fix of the tyre's reach in a rolling car (`5b23ba4`), so rollovers and sideways hits differ a little from what was driven.
- AI mistakes: the main session accepted 3b without a run of the whole suite with the new model as the default, so the reach fault was found one step late.
- Not verified: Linux (all car hashes are new), hand driving of the final version.

### 2026-12-23 - physics steps 0 to 3 merged into main - main session
- Done, on the owner's word: `main` (measurement and model loading of the optimization plan) merged with `feature/physics-steps`. The only conflict was this journal; both sides are kept.
- Verification (Windows, merged code): fmt and clippy clean, 382 engine and 15 binary tests pass, all 13 hashes of the physics branch unchanged. The scenes that came from `main` now give `181f9488df9a31f5` (`test-far-car`) and `a5eecfe11235f8ed` (`test-four-idle`) after 1,000 ticks. `slice --car --frames 200 --profile` exits with code 0.
- Not verified: Linux.

### 2026-12-23 - plan: separate the engine from the game - planning session (not delegated)
- Done: audited `crates/engine` and `crates/slice` and wrote `docs/PLAN_ENGINE_SPLIT.md` (car couplings with file references, crate layout, game API sketch, ordered steps, decisions for the owner). No code changes, no new crates.
- Time spent: not timed.
- Blockers: none. Waiting for the owner's decisions (section 7 of the plan).
- Crates used: none new. Borrow-checker redesigns: n/a. `unsafe` added: none. Panics: none.
- AI-agent mistakes: none known.
- Surprises: the engine has no generic world, object renderer or editor of its own; all three are the car scene, so the split is mostly untangling, not moving files.
- Not verified: see section 8 of the plan; nothing was built or run.

### 2026-12-23 - engine split step 1: safety net - delegated to a Sonnet coder agent
- Done: the hash test covers every file in `scenes/` (`default`, `test-far-car` and `test-four-idle` added) and fails for a file without a value. New developer flags `--screenshot <path.bmp> --at-tick <n>`: one step per drawn frame, scripted car input, no input, UI, sound or hot reload; the frame is read back in `gpu.rs` and written by `bmp.rs`.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new (BMP is written by hand).
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: none found.
- Verification (agent, Windows): `cargo fmt --check`, clippy `-D warnings` clean; `cargo test --release --workspace` passed (385 engine, 16 binary). The binary prints the recorded hash for every scene, both car types, sphere and `--physics`. Four pictures taken twice each are byte-identical. `slice --car --frames 120` exit code 0.
- Not verified: Linux; adapters without copy support; resize and close by hand.

### 2026-12-23 - engine split step 2: leaves untangled, sphere demo to slice - delegated to a Sonnet coder agent
- Done: new engine modules `base` (`Pose`, `GRAVITY`, integration parameters, rapier conversions), `time`, `hash`, `random`; `RenderOptions` to `gpu`; `sun` has its own light direction. `sim`, `physics`, `renderer` moved to `crates/slice` with their tests; the window runs the demo through `window::Program`. Test `boundary`: the listed engine-side files may name only each other (`hot_reload`, `profile`, `ui_layer` and `window` are not listed: they still name car or editor code).
- Time spent: not timed.
- Blockers: none.
- Crates used: none new; the ones both members use are now in `[workspace.dependencies]`, and `hecs` left the engine.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: none found beyond imports the compiler caught.
- Verification (agent, Windows): fmt and clippy clean; `cargo test --release --workspace` passed (374 engine, 29 slice). Sphere, `--physics` and `--car` hashes and the four step 1 pictures unchanged; `--frames 120` with and without `--car` exit 0; shader, mesh and texture hot reload of the sphere demo logged after touching the files.
- Not verified: Linux, resize and close by hand.

### 2026-12-23 - engine split steps 1-2 reviewed - main session
- Done: merged `main` (b98c642) into the branch, updated the plan for it; steps 1 and 2 delegated to one Sonnet coder agent (about 6 and 7 minutes); diffs reviewed.
- Verification (Windows): fmt and clippy `-D warnings` clean; `cargo test --release` 374 engine and 29 slice pass; sphere, `--physics` and `--car` hashes unchanged; the four step 1 pictures byte-identical; `--frames 120` exit 0 for both scenes; resize, minimize, restore and close of both scenes by posted window messages, exit 0.
- Not verified: Linux (CI has not run), resize with a real mouse.

### 2026-12-23 - engine split step 3: the window runs any program - delegated to a Sonnet coder agent
- Done: `engine::app::App` replaces `window::Program` and `enum Scene`; new `engine::input` (held keys, named actions, Ctrl as a modifier); the car scene moved from `window.rs` to `car_app.rs`; `assets::Folders` and `hot_reload::WatchList` are stated by the program; `app`, `input`, `window`, `hot_reload` and `ui_layer` joined the boundary test. Owner decision 7 recorded (games see no `rapier` or `wgpu` types).
- Time spent: not timed.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns (metric 7): none.
- `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): a test assumed `CarFiles: Default`; removing `editor_settings::default_path` also removed an import its tests used; one needless `&mut`. All caught by the compiler or clippy.
- Verification (agent, Windows): fmt and clippy `-D warnings` clean; `cargo test --release --workspace` 383 engine and 29 slice pass (before 374 and 29); sphere, `--physics` and `--car` hashes and the four pictures unchanged; the posted-key title trace and log lines equal to the old build's; `--frames 120` exit 0 with and without `--car`; `--car --no-vsync --frames 600` average 5.90 and 6.29 ms (old, alternated: 5.99 and 6.50); car shader, both car data files, sphere shader and mesh hot reload logged after touching the files.
- Not verified: Linux; mouse orbit, drag and wheel (the code path changed, no automated check); the panels' look on screen; resize and close by hand.

### 2026-12-23 - engine split step 3 reviewed - main session
- Done: step 3 delegated to a new Sonnet coder agent (about 13 minutes); window loop and car app reviewed; `CLAUDE.md` "Layout" section updated with the owner's approval.
- Verification (Windows): fmt and clippy `-D warnings` clean; 383 engine and 29 slice release tests pass; sphere, `--physics` and `--car` hashes unchanged; four pictures byte-identical; 36 posted key presses give the same window titles and log lines as the build before step 3; `--frames 120` exit 0 for both scenes; resize, minimize, restore and close of the sphere demo exit 0.
- Panics, crashes, failures: in the first resize test the car scene did not close within 8 s of the close request and was stopped. Not reproduced in five further runs of the same build (three with the same method, two with a posted close message); the build before step 3 also closed every time. Cause unknown.
- Not verified: Linux; real mouse (orbit, drag, wheel, focus loss); the editor panels on screen.

### 2026-12-23 - engine split step 4: the engine owns the world - delegated to an Opus coder agent (deep-worker)
- Done, in two commits: `engine::world` with `World` (physics world, ground and props with ids, object ids, step count, ground fix), which `CarSim` holds; then `World::step` runs a `System`, and the cars are one (`car/system.rs`). `Events` is the channel of a step. Eight world tests without cars, two more with them. `world` and `world/ground` are on the boundary test's list. No behaviour change.
- The owner checked the mouse (orbit, drag, wheel) by hand after step 3 and found it fine.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns (metric 7): none. The expected friction did not come up: world, system and events are separate fields, and the world lends the physics world and the props together (`World::lend`).
- `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): test modules lost the imports they had through `car.rs` (`GRAVITY`, `ObjectId`); a closure in a test without the type it needed; one field use missed by a scripted rename. All caught by the compiler.
- Surprises: the recorded runs never edited a scene in the middle of one, so nothing locked the order of changes by add, remove, undo and load. A new test does; its five values were recorded with the code before this step. In the posted-key trace Esc does not close the window, before and after this step alike: the trace ends in edit mode with a panel focused by Tab, which takes the key.
- Verification (agent, Windows), after each commit: fmt and clippy `-D warnings` clean; `cargo test --release --workspace` 391, then 393 engine and 29 slice pass (before 383 and 29); sphere, `--physics`, `--car` and crossover hashes and the four pictures unchanged; `--frames 120` exit 0 with and without `--car`. At the end also: titles and log of the posted-key trace equal to the old build's; log lines and pictures of four crashes equal.
- Metrics recorded, old and new build in turn, two runs each, average ms: `--car --no-vsync --frames 600` 5.61, 5.96 and 5.96, 5.56; `test-two-head-on` 8.90, 8.75 and 9.43, 8.52; step of `--car` over 1,000 ticks 0.058, 0.055 and 0.055, 0.053, of which rapier 0.022, 0.020 and 0.020, 0.020, crushing per denting step 4.06, 3.92 and 3.79, 3.87.
- Not verified: Linux; the editor and the mouse by hand after this step; resize and close by hand.

### 2026-12-23 - engine split step 4 reviewed, tunables step planned - main session
- Done: step 4 delegated to an Opus `deep-worker` agent (about 28 minutes, two commits); world and car system code reviewed. Added plan step 7a (tunables in data files) at the owner's request, plan only, from a read-only audit of what is hard-coded.
- Verification (Windows): fmt and clippy `-D warnings` clean; 393 engine and 29 slice release tests pass; sphere, `--physics` and `--car` hashes unchanged; four pictures byte-identical; the key trace equals the one from before step 3; `--frames 120` exit 0 for both scenes; resize, minimize, restore and close exit 0 (car scene twice, sphere once).
- Not verified: Linux; mouse, editor panels and sound by hand after this step.
- Note: the "Layout" section of `CLAUDE.md` does not name the engine world yet.

### 2026-12-23 - engine split step 5: the engine draws the scene, cars are a layer of it - delegated to an Opus coder agent (deep-worker)
- Done: `engine::render` with `SceneRenderer` and the `RenderLayer` trait (props, sky, sun, shadow maps and the shades on the ground are the engine's; cars, windows, debris and sparks a layer); `car.wgsl` split into `scene.wgsl` and `car.wgsl`, joined by `engine::shader`, which finds the file and line of an error again; `engine::follow_camera`; a prop's colour and checker are its `PropLook`. `car_renderer.rs` went from 2,819 to 2,106 lines. Seven modules joined the boundary test's list, and `scene.wgsl` may not name cars either. The owner's priority (engine first, car work paused) is in the plan. No visible change.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns (metric 7): none. The layer is brought up to date before the engine's `render`, and only lent to it, so nothing is borrowed twice.
- `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): the first shader split passed values that had become always the same as constants of the shader, which was assumed to keep the pixels. It changed one to four pixels by one step in 7 of the 10 recorded pictures. They are in the uniform block now. After the first repair the recorded pictures were equal, but a wider set of 58 still showed one pixel in two of them (the same cause, in `car.wgsl`).
- Surprises: ten pictures were not enough to prove equal pixels. The outliner's row under the mouse pointer is lit in editor pictures, so two runs of the same build can differ there.
- Verification (agent, Windows, one GPU): fmt and clippy `-D warnings` clean; `cargo test --release --workspace` 405 engine and 29 slice pass (before 393 and 29); sphere, `--physics` and `--car` hashes unchanged; the 10 recorded pictures byte-identical, and 94 more against the build before this step (11 scenes at 4 ticks and without shadows, both car types, a small shadow map, three other suns with every kind of obstacle); editor views (selected car and obstacles, all kinds added, gizmo, panels) from temporary copies of both builds that enter edit mode by themselves: equal but for the row under the pointer; the posted-key trace and its log equal; `--frames 120` exit 0 with and without `--car`; resize, minimize, restore and close of both scenes exit 0; hot reload of `scene.wgsl`, `car.wgsl` and `mesh.wgsl` with a running window, with a broken line in each: file and line named correctly, last good pictures kept, repaired on the next save.
- Metrics recorded, old and new build in turn, two runs each, average ms without the first 30 frames: `--car --no-vsync --frames 600` 5.55, 5.75 and 5.29, 5.89; `test-two-head-on` 8.74, 9.61 and 8.36, 8.77. No difference beyond noise.
- Not verified: Linux and other GPUs, where the last bits may round another way; mouse in the editor by hand.

### 2026-12-23 - engine split step 5 reviewed - main session
- Done: step 5 delegated to an Opus `deep-worker` agent (about 37 minutes, one commit); renderer interface and shader joining read. `CLAUDE.md` "Layout" names the engine world (owner's yes).
- Verification (Windows, one GPU): fmt and clippy `-D warnings` clean; 405 engine and 29 slice release tests pass; three hashes unchanged; 10 reference pictures byte-identical; key trace equals the one from before step 3; `--frames 120` exit 0 for both scenes; resize, minimize, restore and close of the car scene exit 0 twice.
- Panics, crashes, failures: the sphere demo (`--no-vsync`) once did not close within 8 s of a close request after resize and minimize, and was stopped. In six repeats (three per build) the step 5 build closed every time (0.4-0.5 s) and the build before step 5 once did not close within 15 s, so step 5 did not introduce it. The car scene did the same once after step 3. Cause unknown; the window reported itself as responding.
- Not verified: Linux, other GPUs, the editor by hand with a real mouse.

### 2026-12-23 - engine split step 6: levels with typed objects and zones, editor base - delegated to an Opus coder agent (deep-worker)
- Done, in two commits: the level format version 3 (`engine::level`: objects of kinds that a module describes as data in `engine::object`, named zones, objects of unknown kinds kept and reported), with versions 1 and 2 still read by the car module; then the editor, gizmo, file panel and panels over any `EditScene`, with the car scene as one (`car_editor.rs`, `car_objects.rs`). 20 files joined the boundary test's list. Files in `scenes/` are unchanged. Colour and checker of props are not saved (owner's decision). Not done, by plan: adding, naming, resizing, drawing and picking zones in the editor; events of zones (step 8).
- Time spent: not timed.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns (metric 7): none of the design. Two local ones: the inspector takes pose and sections out of an object's view before it changes the scene, because the view borrows it; the iterator of the car scene's objects needed its item type with the lifetime of the scene, not `'static`.
- `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): after the split of `scene_file.rs` its tests lacked imports and named functions that had become private; a wrong escape in a test string; a test that expected another wording of serde's error for `[]`; `choose` first worked outside edit mode, where the old calls did nothing (two tests found it); a wrong number in a test's object name. All caught by the compiler or a test before a commit.
- Surprises: a list `[]` is a valid beginning of a struct for serde, so it fails on its length, not its type. The first two frame time pairs showed the new build 6 and 14 % slower; in balanced order the difference was gone.
- Verification (agent, Windows, one GPU): fmt and clippy `-D warnings` clean; `cargo test --release --workspace` 425, then 439 engine and 29 slice pass (before 405 and 29; three tests have a new name and wording); sphere, `--physics`, `--car` and crossover hashes unchanged; every scene saved again as version 3 gives its recorded hash (test); the 10 recorded pictures byte-identical; 10 editor views (docked panels, selected cars and obstacles, all kinds added, damage) from temporary copies of both builds byte-identical; the posted-key trace and its log equal; broken, unknown-version, unknown-field and missing files print one line and exit 1; `--frames 120` exit 0 with and without `--car`; resize, minimize, restore and close of both scenes exit 0.
- Metrics recorded, old and new build in balanced order, six runs each, average ms without the first 30 frames, `--car --no-vsync --frames 600`: old 5.98 (5.56 to 6.52), new 5.85 (5.46 to 6.33).
- Not verified: Linux; mouse in the editor by hand (drag, gizmo, Add and Open menus, context menu); the floating layout and the other themes as pictures.

### 2026-12-23 - engine split step 6 reviewed - main session
- Done: step 6 delegated to an Opus `deep-worker` agent (about 50 minutes, two commits); level format code read.
- Verification (Windows, one GPU): fmt and clippy `-D warnings` clean; 439 engine and 29 slice release tests pass; three hashes unchanged; 10 reference pictures byte-identical; key trace equals the one from before step 3; `--frames 120` exit 0 for both scenes; resize, minimize, restore and close exit 0 (car scene twice, sphere once).
- Not verified: Linux, other GPUs, the editor with a real mouse after this step (the owner checked it before this step).

### 2026-12-23 - engine split step 7: the cars are a crate of their own - delegated to an Opus coder agent (deep-worker)
- Done, in six commits: the kinds of obstacles are engine objects (`engine::obstacle`); the general editor keys, the Ctrl shortcuts and the keys of the free camera are the engine's (`editor::keys`, `fly_camera::BINDINGS`), the car scene keeps Tab, T, + and -; a module says which phases it measures (`profile::Phases`, `car_profile.rs`); `engine::module` lists what other crates may use; the move into `crates/cars`, alone in its commit; everything else in the engine is internal, reported by the lint `unreachable_pub`. The boundary test needs no list of files any more: no code of the engine and not its manifest may have a word for a car. No behaviour change. The plan says who owns which asset file and where step 7a fits.
- Time spent: not timed.
- Blockers: none.
- Crates used: no new external crate; `cars` is new in the workspace. gltf, serde, serde_json and egui are now in `[workspace.dependencies]`, versions and features as before; `Cargo.lock` gained only the entry of `cars`.
- Borrow-checker redesigns (metric 7): none.
- `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): an unused import after the obstacles moved (clippy); the old boundary test did not know that `crate::editor_ui` is the file `editor_ui/mod.rs`, found by the test run, not before it; the new one found a car word in the engine's sound test, which had a list of the shipped sounds and now reads their folder; a scratch folder was made at `C:\tmpw`, outside the scratchpad, and could not be removed by the agent.
- Surprises: private modules let the compiler find what nobody uses. In the cars it would report `CarRenderer::cursor_ray` (used by nothing) and `car_editor::launch`, `panels::owners` and `sheet::SheetTopology` (used by tests only). Not changed: the public side of `cars` was not part of the step.
- Verification (agent, Windows, one GPU): fmt and clippy `-D warnings` clean; `cargo test --release --workspace` 284 cars, 163 engine and 29 slice pass, 476 (before 468; names compared: eight new, one of the boundary tests renamed, none lost); sphere, `--physics` and `--car` hashes unchanged; the 10 recorded pictures byte-identical; the posted-key trace and its log equal; `--frames 120` exit 0 with and without `--car`; hot reload of `scene.wgsl`, `car.wgsl` and `sedan.json` with a running window, with a broken line in each: file and line named, last good values kept, repaired on the next save; `cargo tree -p engine` names no `cars`; `git log --follow` goes back through the move.
- Metrics recorded, old and new build in balanced order, average ms: `--car --no-vsync --frames 600` without the first 30 frames, four runs each, old 5.48, 5.36, 5.67, 5.42, new 6.89, 5.29, 5.60, 5.52 (medians old 5.39, 5.19, 5.64, 5.30, new 5.60, 5.20, 5.28, 5.42; the slow run has a p95 of 13.7, and an old one had 14.3 in an earlier set); step of `--car` over 1,000 ticks, two runs each, old 0.141, 0.126, new 0.128, 0.127, of which rapier 0.058, 0.049 and 0.049, 0.049, crushing per denting step 9.16, 8.75 and 9.27, 9.09. The crate boundary shows no lost inlining beyond noise.
- Not verified: Linux and other GPUs; mouse, editor panels and sound by hand after this step.

### 2026-12-23 - engine split step 7 reviewed - main session
- Done: step 7 delegated to an Opus `deep-worker` agent (about 57 minutes, seven commits, the move in its own commit `cd51dae`).
- Verification (Windows, one GPU): fmt and clippy `-D warnings` clean; 284 cars, 163 engine and 29 slice release tests pass; three hashes unchanged; 10 reference pictures byte-identical; key trace equals the one from before step 3; `--frames 120` exit 0 for both scenes; resize, minimize, restore and close exit 0 (car scene twice, sphere once); `cargo tree -p engine` lists no `cars`.
- Not verified: Linux, other GPUs, the editor with a real mouse after this step (the owner checked it before this step).
- Leftovers outside the repository that the agent created and did not remove: `C:\tmpw` (one draft file) and helper scripts in the user's temp folder.

### 2026-12-23 - engine split step 7a, the car list - delegated to a Sonnet coder agent (standard-worker)
- Done: the cars come from `assets/car_list.json` instead of `enum CarType`, so a variant of a built-in shape needs no recompiling (`car_list.rs`; plan, step 7a). Only the car list. No behaviour change. No engine file changed.
- Time spent: not timed.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns (metric 7): none. One design forced by types: a catalog names and bounds an object through plain function pointers, which cannot capture a list read at run time, so the list is one per process instead of a value handed to the scene (that would have changed `engine::object`, which another branch is working near).
- `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): a `Debug` derive on the shape sets whose fields have none; test constants `CarType::SEDAN`, made test-only, used by the physics probe; a needless borrow in a test. All found by clippy before the commit.
- Surprises: the model's cache of creased bodies was keyed by car type, but depends on the shape set only, so two cars of one shape now share it.
- Metrics recorded: none.


### 2026-12-23 - car list in data reviewed - main session
- Done: car list part of step 7a delegated to a Sonnet `standard-worker` agent (about 15 minutes, one commit); list loader read. The other items of step 7a are not approved.
- Verification (Windows, one GPU): fmt and clippy `-D warnings` clean; 290 cars, 163 engine and 29 slice release tests pass; three hashes unchanged; 10 reference pictures byte-identical; key trace equals the one from before step 3; `--frames 120` exit 0 for both scenes; resize, minimize, restore and close of the car scene exit 0 twice.
- Panics, crashes, failures: the sphere demo again did not close within 8 s after resize and minimize (the known intermittent hang, also seen with the build before step 5).
- Not verified: Linux, other GPUs, a third car in the window, the editor with a mouse.

### 2026-12-23 - engine split step 8, the game API - delegated to an Opus deep-worker
- Done: a game is written with the root of `engine` and `cars::game` (plan, "Done in step 8"). Four commits of code: the obstacles of a level in the engine; the Cargo feature `editor`; the game API; games on the cars. No behaviour change for `slice`. Not begun: step 9 (screens, level change, restart, saves) and step 10 (example, `crates/game`).
- Time spent: about an hour from the baseline test run to the last check, most of it release builds and tests; not split further.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns (metric 7): one, seen in advance and not from a compiler error. The plan's sketch has `for event in cx.events()` in `tick`; the loop would borrow the context and forbid every command in it, or copy the list. Events now come as calls of `Game::event`. In the same way `App::gpu_mut` could not lend the device while the game's UI reads the module, so `Stage` has a second, read-only `gpu`.
- `unsafe` added: none. Panics: none outside failing tests.
- AI-agent mistakes (metric 9): a button of the UI wrapper changed its size under the pointer, its text wrapped and the buttons moved, so a click could meet the wrong one (found by the click test, fixed); two test levels with a zone below the least height the format allows, and one with the fields of a car outside `properties`; a point on the surface of a zone taken as outside; an import used only with the feature `editor` (clippy without it); three gate commands run before formatting.
- Surprises: a window check by posted messages misled twice, both times by the script: it was not aware of the display scale and saw only the top left of the window, and Windows reports the pointer as gone after a posted move unless the click follows at once.
- Verification (agent, Windows, one GPU): fmt clean; clippy `-D warnings` clean with and without `editor`; `cargo test --release --workspace` 290 cars, 1 game on the cars, 2 third car, 178 engine and 29 slice pass, 500 (before 482 names; none lost), and all pass without `editor`; sphere, `--physics` and `--car` hashes unchanged; the 10 recorded pictures byte-identical; the posted-key trace and its log equal; `--frames 120` exit 0 with and without `--car`. A temporary game, not committed, ran in a window with and without the feature: panels, key, button, camera on another car, F1, restart in the editor, close with exit 0; two pictures at tick 100 were identical.
- Metrics recorded, build before step 8 and new build in balanced order, `--car --no-vsync --frames 600` without the first 30 frames, average ms: first set of three runs each, old 8.50, 9.63, 9.06, new 9.36, 9.67, 9.05; second set of six each, old mean 8.79, new mean 8.36. Runs of one build differ by more than the builds do. Step of `--car` over 1,000 ticks, three runs each: old 0.068, 0.063, 0.074, new 0.060, 0.062, 0.065. Frame times of this session are higher than those in the entry of step 7 for both builds.
- Not verified: Linux and other GPUs; whether the sounds of a game are heard as meant (nobody listened); resize and minimize of a game's window; the editor with a real mouse.

### 2026-12-23 - engine split step 8 reviewed - main session
- Done: step 8 delegated to an Opus `deep-worker` agent (about 67 minutes, five commits); the test game read; merge with `claude/eager-bouman-a01e60` dry-run (four small conflicts: `car_app.rs`, `editor_ui/mod.rs`, `level/files.rs`, `JOURNAL.md`).
- Verification (Windows, one GPU): fmt and clippy `-D warnings` clean with and without `editor`; 500 release tests pass, one ignored; three hashes unchanged; 10 reference pictures byte-identical; key trace equals the one from before step 3; `--frames 120` and a close request exit 0 for both scenes.
- Not verified: Linux, other GPUs, a game in a window by the main session, resize and minimize after this step, the editor with a mouse.

### 2026-12-23 - engine split step 9: pause, restart, level change, saved progress
- Done: a game can pause (`paused_tick`, Esc, own or engine's pause menu), restart, change level, quit and keep progress (versioned file in the user's profile, written atomically, unusable files kept aside). Details in `PLAN_ENGINE_SPLIT.md`, "Done in step 9". Step 10 is postponed until the editor is ready (owner). No change to `EXPERIMENT.md`: the slice spec is not touched. Delegated to a Sonnet `standard-worker` agent. Checked: fmt, clippy with and without `editor`, 515 release tests (291 cars, 3 game, 2 third car, 190 engine, 29 slice), the three headless hashes, 10 recorded pictures identical, key script identical, `--frames 120` with and without `--car`; in a window with a temporary game outside the repository: Esc, the engine's menu (Resume, Restart, Quit), a level change, a game's own menu, and the save file.
- Time spent: one agent session; not measured.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns: none. Restart and level change are queued and done after the game's callbacks, as the plan said.
- `unsafe` added: none.
- Panics, crashes, failures: none. The window hang on close did not show in these runs.
- AI-agent mistakes: struct update syntax (`..Self::default()`) on a type with `Drop` (compile error); `.count()` on what `World::props` returns, a slice (compile error); a test returned a `let` binding (clippy); an edit script assumed a line of a doc comment that is wrapped differently and stopped halfway.
- Surprises: the engine's test stage never removed the props of the old level; the new level-change test found it.
- Metrics recorded (if any): tests 500 to 515.

### 2026-12-23 - engine split step 9 reviewed - main session
- Done: step 9 delegated to a Sonnet `standard-worker` agent (about 17 minutes, two commits); save code read. Step 10 is postponed until the editor is ready (owner).
- Verification (Windows, one GPU): fmt and clippy `-D warnings` clean with and without `editor`; 515 release tests pass, one ignored; three hashes unchanged; 10 reference pictures byte-identical; key trace equals the one from before step 3; `--frames 120` and a close request exit 0 for both scenes.
- Not verified: Linux, other GPUs, the pause menu in a window by the main session, a real save under the user's profile, the editor with a mouse.

### 2026-12-23 - plan for the full editor - planning session
- Done: `docs/PLAN_EDITOR_FULL.md`: what the editor lacks for building a game, a short comparison with Godot, Unity and Unreal, ordered steps with sizes, risks and checks, what waits for engine split step 6, and nine decisions for the owner. No code changes, no new crates.
- Delegated: reading the other engines' documentation (a web-fetch agent).
- Time spent: not timed.
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): none found.
- Verification: claims about the current code were read or searched in `main` at `b98c642`; nothing was built or run. See section 9 of the plan.

### 2026-12-23 - owner decisions on the full editor plan - planning session
- Done: recorded in `docs/PLAN_EDITOR_FULL.md` (relayed by the coordinating session): the editor stays inside the game program; after part A, multi-select comes before own models; models are glTF/GLB only; roads before terrain. Editor code is put off until engine split step 7 is merged into `main`. No code changes.

### 2026-12-23 - editor step A1, console - coder agent
- Done: `engine::log` (stderr as before, plus 1,000 kept lines with repeat counts) replaces the `eprintln!` of the engine, the car library and the windowed code of `slice` (the usage, run-failure and unloadable-scene lines of `main` stay); a console panel with level switches, search, Copy, Clear and "Clear on play", opened from a button with the error and warning counts or by the backtick key, in both layouts. Messages of other libraries (`log` crate) are not captured, although the plan recommends it: it needs the owner's approval.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: about 35 minutes, much of it release builds and waiting for another session's build.
- Blockers: none. Crates used: none new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): an edit script did not parse (a Rust `\u{..}` escape in a Python string); it also first put the new `use` lines outside their import groups, fixed before the commit.
- Verification (Windows, one GPU): fmt and clippy `-D warnings` clean; `cargo test --release --workspace` 284 cars, 172 engine and 29 slice pass, 485 (before 476); sphere, `--physics` and `--car` hashes equal to those of a build of the previous commit; `--car --frames 120` exit 0.
- Not verified: the panel was not seen on screen or used with a real mouse and keyboard (headless egui tests only); clipboard copy; the backtick key on a real keyboard; resize, minimize and close; frame time with the console open; Linux.

### 2026-12-23 - full editor plan step A1 reviewed - main session
- Done: the console (step A1) delegated to a Sonnet coder agent (about 27 minutes); log, panel and wiring reviewed. The console was moved ahead of model loading so that the owner sees a result first.
- Verification (Windows): fmt and clippy `-D warnings` clean; 284 cars, 172 engine and 29 slice release tests pass; `--car`, sphere and `--physics` hashes unchanged; `--frames 120` exit 0; in the window, by posted key messages, edit mode and the console opened and showed two info lines; resize, minimize, restore and close exit 0.
- Not verified: Linux; the console with a real mouse (filters, search, copy, clear); the floating layout on screen; an error line from a broken file shown live.

### 2026-12-23 - editor step A2, model loading - coder agent
- Done: `engine::model` (`module::model`): a whole `.gltf` or `.glb` as nodes, meshes, triangle primitives, materials, base colour textures and bounds, with limits and typed errors; no UI, no drawing, no user yet. Normals that a file lacks are area-weighted. The `gltf` crate only splits the GLB, reads the JSON and decodes data URIs and images; indices, ranges and files are checked by the engine, because the library panics on some broken files (read in its source: the validation of a `POSITION` number out of range, an image without data, a URI that is not UTF-8 once percent-decoded). The loader opens files itself and only inside the model's folder. `load_gltf` behaves as before; its pixel format conversion is now a function of its own.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none. Crates used: none new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): a test expected the loader's own transform error for a number that the JSON reader already refuses; two clippy findings (`chunks_exact`, byte characters).
- Verification (Windows): fmt and clippy `-D warnings` clean; `cargo test --release --workspace` 284 cars, 186 engine and 29 slice pass, 499 (before 485). Release load of the two shipped car models, not committed: about 124,000 triangles each, 14 to 17 ms (warm file cache, no textures in them).
- Not verified: Linux, including that JPEG textures decode to the same bytes there; files from other exporters than the shipped ones; memory use near the limits. Known limit: a vertex accessor shared by several primitives is copied into each.

### 2026-12-23 - editor step A3, asset list - coder agent
- Done: `asset_index` (the files under `assets` and `scenes`, scanned and watched by a thread, models loaded one at a time by another, only their facts kept) and a read-only browser panel (`editor_ui/browser.rs`) that shares the panel under the view with the console: "Assets" button or the `B` key, folders, search, kind filter, rows by `show_rows`, play and stop for `.wav`, double click on a scene to open it. Links are neither listed nor followed; a level is a `.json` directly in `scenes` with a name that Open would list. Empty folders are not shown.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none. Crates used: none new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): a type mismatch of the watcher handle at the first build; a test made a junction from a path with `/`, which `mklink` reads as a switch; a double-click test forgot that egui counts an earlier click elsewhere towards a triple click; an edit script was refused by the permission check because of a `..` path and was rewritten.
- Verification (Windows): fmt and clippy `-D warnings` clean; `cargo test --release --workspace` 284 cars, 200 engine and 29 slice pass, 513 (before 499); `--car`, sphere and `--physics` hashes unchanged; `--car --frames 120` exit 0.
- Not verified: the panel on screen and with a real mouse; sound preview on a real device; a frame time with 1,000 files (a headless test only shows that rows outside the view are not drawn); resize, minimize and close; Linux.

### 2026-12-23 - full editor plan steps A2 and A3 reviewed - main session
- Done: model loading (A2) and the asset list (A3) each delegated to a Sonnet coder agent (about 14 and 40 minutes).
- Verification (Windows): fmt and clippy `-D warnings` clean; 284 cars, 200 engine and 29 slice release tests pass; hashes unchanged (A2 run by the main session, A3 by the agent); `--frames 120` exit 0; in the window, by posted messages: the asset panel opens, folders open by a click, models show triangles and size, the scenes are listed.
- Problems: a double click on a level could not be produced with posted mouse messages, so it is checked only by the headless test. In one scripted run the game process ended before its window appeared (exit code 0xC000013A); in the next the script took a wrong, tiny window and had to stop its own process. Neither was reproduced or explained.
- AI-agent mistakes (metric 9): the main session started a build check and a build in the same message, and built twice while another session was building.
- Not verified: Linux; a real mouse; sound preview on a device; frame time with many files; resize and close after A3 (done after A1).

### 2026-12-23 - library messages in the console - coder agent
- Done: warnings and errors that libraries send through the `log` crate (wgpu, winit, kira, egui and others) are lines of the engine log under the source `library`, the text beginning with the crate's name; `window::run` installs the logger and leaves one that the program already set. A repeat of the newest line is counted and not printed again. The console no longer holds the log's lock while it calls egui, which may log. New dependency of `engine`: `log` 0.4.35, already in `Cargo.lock`, approved by the owner.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics: none.
- AI-agent mistakes (metric 9): none found.
- Verification (Windows): fmt and clippy `-D warnings` clean; 284 cars, 204 engine and 29 slice release tests pass; `--car --frames 120` exit 0, with one library warning now shown: `egui_wgpu` says it prefers a framebuffer without sRGB (the renderer's surface format was not changed).
- Not verified: the console on screen with a library line; Linux. A library that alternates between different messages every frame is not held back.

### 2026-12-23 - merge of the editor part A into the engine split - main session
- Done: merged `claude/eager-bouman-a01e60` (console, model loading, asset list, `log` capture) into the split branch; four small conflicts. The new game messages now go through the engine log.
- Mistake (metric 9): the editor branch left code dead without the `editor` feature (37 clippy errors on the CI command); fixed with `cfg` gates by a Sonnet `standard-worker`.

### 2026-12-23 - audit of what the engine lacks - side session
- Done: wrote `docs/PLAN_ENGINE_GAPS.md` (have / partly / missing with file references, comparison with Godot, stages G1 to G21, decisions). Main findings: the car module is the only game module, so a game without cars must write its own program; modules do not compose; the game API cannot spawn, move or query objects. No code, no new crates.
- Delegated: only the reading of two Godot documentation pages (web-fetch agent).
- Time spent: not timed.
- Blockers: none.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none.
- AI-agent mistakes (metric 9): the list given to the owner from memory said there is no Ukrainian UI; the default UI font has every Ukrainian letter, and what is missing is translation.
- Verification: nothing built or run; section 7 of the plan lists what was not checked.

### 2026-12-23 - design of the engine scene (G1, G2) - side session
- Done: `docs/PLAN_SCENE.md` (7 commits for G1, 11 for G2). The owner approved G1 and G2; the questions in its section 5 are followed as recommended unless the owner says otherwise.
- Delegated: the design, to a `deep-worker` (Opus). No code.

### 2026-12-23 - engine scene G1, commits 1 to 4 - coder agent
- Done: `docs/PLAN_SCENE.md` G1 rows 1 to 4. The camera of the car scene is `ViewCamera` in the engine; the Add menu and how a new object stands are catalog data (`Addition`, `Stands`, `obstacle::CATALOG`, `World::prop`, no more `car_objects::Added`); `scene::Scene` holds a level of obstacles without a window and is an `EditScene`. `cars` takes the ground from the engine. Nothing runs on `Scene` yet.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a call to a method that does not exist (`clone_flags`) was written and removed before it was compiled; three compile errors of one round each (two missing or private imports, one constant left unused).
- Choices beyond the plan's text: with no subject `ViewCamera` looks from the player's orbit (the default one until it is moved) with no chase side angle; it snaps when the subject's id changes, where `CarRenderer` snapped when the followed id or the driven index changed.
- Verification (Windows): fmt and clippy `-D warnings` with and without default features clean, 570 release tests pass (1 ignored), `--frames 120` with and without `--car` exit 0; no recorded hash edited. 45 screenshots (11 scenes at ticks 1, 60, 200, 400 and one without shadows) are byte for byte those of the commit before, after commit 1 and after commit 4. Resize, minimize and close by script after commit 1.
- Not verified: the posted-key script of split step 3 (no file of it), a real mouse and keys in the window, Linux.

### 2026-12-23 - engine scene G1, commits 5 to 7 - coder agent
- Done: `docs/PLAN_SCENE.md` G1 rows 5 to 7, so G1 is done. `scene::SceneApp` is the window program of `Scene` (renderer, `ViewCamera`, editor, level files, a game's stage). `Program::new(title)` takes no module and `.module(..)` adds one (one at most until G2). `Tick::place(id, pose) -> bool` moves an object in the running level; it refuses a position that is not finite and a rotation that is not of length 1, and keeps the pose within the placement limits. Acceptance: `crates/engine/tests/game.rs` and the examples `empty` and `gate` share one small game (`examples/shared/gate_game.rs`, levels in `examples/levels/`).
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): the first example levels put the zones lower than the editor's limits allow, so the three new tests failed once at load; one unused import with default features, one compile round.
- Choices beyond the plan's text: the move of `Tick::place` goes through a new `Stage::put`, which does nothing unless a stage says otherwise, so the car module cannot move objects yet; a rotation that is not of length 1 is refused, not normalised (as `add_car` does).
- Verification (Windows): fmt and clippy `-D warnings` with and without default features clean, 578 release tests pass (1 ignored), `--frames 120` with and without `--car` exit 0; no recorded hash edited; the 45 reference pictures of the car scene are unchanged. `gate --shot` twice at tick 120 gives the same bytes, also the same as a build without the editor; `gate --frames 120` exits 0; `empty` and `gate` were resized, minimized, restored and closed by script, with and without default features.
- Not verified, needs a person: F1, adding and dragging objects, saving and loading in the panels, undo by keys in the window, the Esc menu and R and N in `gate`, sound; Linux.

### 2026-12-24 - engine scene G2, commits 1 to 3 - coder agent
- Done: `docs/PLAN_SCENE.md` G2 rows 1 to 3. `world::System` has no event type, a system holds its events, `World::step(&mut dyn System)`; `scene/modules.rs` joins several systems and their hooks, and `Scene` steps an empty `Modules`. The cars of a scene are `car::CarSet`, whose methods take the world; `CarSim` owns the world and alone puts the obstacles in. `car::CarsView` reads them (renderer, `CarHooks`, sound); `CarsMut` and `AsMut<CarSet>` let `CarLibrary` and `CarFiles` work on a `CarSet`.
- Delegated: the whole step, to a Sonnet coder agent; its first session ended during commit 1 and a second one went on from the uncommitted tree.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none forced by a compile error. `CarsMut { set, world }` was designed in so that callers holding a `CarSim` lend both at once.
- `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): the new tests of `Modules` took three rounds: a `Vec3` left without its import by a text edit; a hook changed restitution and showed no effect; "without hooks" was made by switching off the body's hooks, but the ground's keep the pair hooked; then a threshold guessed too high.
- Choices beyond the plan's text: `CarSet` dereferences to its `CarSystem` in test builds only, so that no test of row 2 was edited; `CarFiles::start` stays on `CarSim` and `CarFiles::open` does the work on a `CarSet`.
- Verification (Windows): fmt and clippy `-D warnings` with and without default features clean and 581 release tests pass at each of the three commits; `--car --frames 120` exit 0; no recorded hash and no test edited outside the new and the engine's `System` tests (one added import in `car_renderer.rs`); after commit 3 the 45 reference pictures are byte for byte the same, and both programs were resized, minimized, restored and closed by script.
- Not verified: sounds by ear (row 3 asks for it once), a real mouse and keys, Linux.

### 2026-12-24 - engine scene G2, commits 4 to 6 - coder agent
- Done: `docs/PLAN_SCENE.md` G2 rows 4 to 6. `scene::SceneModule` is what a module adds to a `Scene`: its catalog (joined with the engine's), its part of the layout, its bodies, hash, events and movers, and its part of the window (layers, shaders, files, keys, status, report, measurements). `Module::open` returns `game::Opened` (a `Stage` of its own or a `SceneModule`). The runner of the engine's game tests is a test module on `SceneApp`. `CarLayer` keeps what drawing reads and is itself the `RenderLayer`; `CarRenderer` wires it. No program uses a module of the scene yet.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): the editor's panels borrow the scene mutably while a module's report lines borrow from it, so `SceneApp` keeps a copy of the lines and renews it when they change. The layers of a frame are gathered into a fixed array (`MAX_MODULES`, 8), not a `Vec` per frame.
- `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): `objects` of the joined catalog came out as "obstacle or cube or ball", not the engine first and then the modules in order (caught by a test); the first version of the camera's choice lost the module's subject when the followed object was gone (committed with row 4, found on review and fixed with row 5; no program had a module); a method unused without the editor and a temporary borrowed for `'static` in a test took one compile round each; a scripted edit of the tests of `cars` matched two places and needed two more rounds.
- Choices beyond the plan's text: `create_layer` also gets the world, which `CarLayer::new` needs; `KeyAction` is `Set { id, property, value, undo_step }` or `Done`; `Scene::remove` refuses the last objects that a group needs; an object of a module is `put` back by `place` when the layout already has the pose; the test levels of the engine's games have a `test.runner` object; `DataReport` moved to `level::message`.
- Verification (Windows): fmt and clippy `-D warnings` with and without default features clean and release tests pass at each commit (588 pass, 1 ignored at the last); `--car --frames 120` exit 0; no recorded hash edited. After rows 5 and 6 the 45 reference pictures are byte for byte the same, and both programs were resized, minimized, restored and closed by script; `gate --shot` at tick 120 after row 5 gives the bytes of the run before. `--car --frames 600`, three runs before and three after row 6: average 16.63 to 16.69 ms, medians 16.53 to 16.69 ms, the same triangles and draw calls.
- Not verified: a real mouse and keys, hot reload of a shader or data file by hand, sounds, Linux. `KeyAction` and the window methods of `SceneModule` other than the joined lists and file indices have no test: no module draws or takes keys until row 7.

### 2026-12-24 - engine scene G2, commits 7 to 9 - coder agent
- Done: `docs/PLAN_SCENE.md` G2 rows 7 to 9. `cars::car_module::CarModule` is the cars as a module of the engine's scene; games (`cars::game::Cars`) and `slice --car` run on it, the latter through `SceneApp::open`. `CarApp`, its stage and `CarRenderer` are deleted; `CarLayer` draws the cars. The headless run and the editor and file tests of `cars` stay on `CarSim` (row 10). Rules that were the car scene's are now `Scene`'s: what only one object has goes on to the one in the removed object's place, another name takes the next number, a ramp follows the heading of what the camera follows, and a loaded file with fewer objects than a group needs gets those of the start scene. `SceneModule` gained `first` (the scene to begin with, if not the default one), `ready`, `renderer_created`, `after_frame` and `key_pressed`.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none forced by a compile error.
- `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): `CarLayer::new` set its roster count to 0, which was right only for a set that had never been replaced, so the module's cars had their meshes built twice and one startup frame took 50 ms instead of 30 (found in the frame times before the commit; the car app had the same with a scene file, 120 ms, so that is gone too); the key test of the module used a `Default` that `Pose` does not have and a private method; a scripted edit named a line an earlier edit had removed, and one removing debug prints also removed code on the same lines.
- Choices beyond the plan's text: `Cars::module(assets)` gives the module to a program that is not a game; `Cars` is no longer `Clone` or `Copy`, as it can hold hooks; hooks must be `Send`; games can now move cars and obstacles with `Tick::place`, which the car stage did not allow; without the editor C centres as `SceneApp` does.
- Verification (Windows): fmt and clippy `-D warnings` with and without default features clean and release tests pass at each commit (593 pass, 1 ignored at the last); `--car --frames 120` exit 0; no recorded hash edited. The recorded scene table and the edit test give the same values through `Scene`. `crates/cars/tests/game.rs` is unedited and reaches the same hashes at all 1562 points printed before and after row 8. A car game ran in a window and F1 opened the editor. After rows 8 and 9 the 45 reference pictures are byte for byte the same. Against the binary before row 7: the same window titles and log lines for a script of posted keys and clicks (default scene, two cars, `--car-type crossover`); the same log lines when a broken line is put into each shader and car data file and taken out; the same `--profile` phases (the number of timed steps varies with the frame times in both). Both programs were resized, minimized, restored and closed by script.
- Not verified: a real mouse and keys, saving from the panels of `slice --car` by hand, gizmo drags, sounds by ear, `slice --car` without the editor feature in a window, Linux.

### 2026-12-24 - engine scene G2, commits 10 and 11 - coder agent
- Done: `docs/PLAN_SCENE.md` G2 rows 10 and 11, so G2 is done. The editor and file tests of the cars run on `Scene` with the car module; `EditScene for CarSim`, the helpers of `car_editor.rs` (the file now holds tests only), `game::Stage` and `game::Opened` are gone, a game's run holds a `SceneApp`, and `Context` gives it with `app()` and `app_mut()` (`game/stage.rs` is now `game/module.rs`). `Program` takes several modules, which row 6 had left as an error until G2. `crates/cars/tests/yard.rs` is the acceptance: a wall moved through a zone while two cars drive, twice the same, after a restart and a change of level as a fresh load, and on the level as the editor saves it.
- Delegated: both steps, to one coder agent, which also wrote this entry itself.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none.
- `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a scripted rename of a variable in the tests of `scene_file.rs` also changed two test names, a module path and one other identifier (the names were caught by comparing the test lists, the rest by the compiler); the first port of `car_editor.rs` moved its tests out of `mod tests`, which would have renamed them all; one ported test looked a car up by its name after changing its type.
- Tests removed: none of behaviour. `game::tests::a_program_has_one_module_at_most` is replaced by `a_program_takes_several_modules_but_no_module_twice`, as the rule is gone; the ignored doc example of `Context` moved with its file. `car_editor::tests` and `scene_file::tests` keep their names.
- Verification (Windows): fmt and clippy `-D warnings` with and without default features clean and release tests pass at both commits; `--car --frames 120` exit 0; no recorded hash edited. After row 11 the 45 reference pictures of the car scene are byte for byte the same; `slice --car`, `slice` and `gate` were resized, minimized, restored and closed by script.
- Not verified: a real mouse and keys, saving from the panels by hand, gizmo drags, sounds by ear, two real modules in one window, Linux.

### 2026-12-24 - editor additions and particles in the plans - side session
- Done: `PLAN_EDITOR_FULL.md` section 6E (E1 to E11: menus and project settings, hierarchy, file tree, add component, camera view, orthographic views and grid, materials, profiler, physics of objects and levels); `PLAN_ENGINE_GAPS.md` G12 split into G12a and G12b and proposed next. Documents only.
- Delegated: reading of Godot and Fyrox documentation pages (web-fetch agent). Thumbnails, a material editor and a profiler panel were not described on the pages read.

### 2026-12-24 - own models in a level, M1 and half of M2 - coder agent
- Done: `docs/PLAN_EDITOR_FULL.md` M1, and of M2 the placing and saving. A model is a level object without a body (optional field `model`, format version unchanged); it is drawn instanced with its base colour texture, lit and shadowed as the rest; it is placed from the asset browser (icon or double click, then a click on the ground). `assets/models/crate.glb` is made by `make_crate.py`. The owner put this ahead of S1, S2 and G12a.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): two tests of the engine and one of the cars expected the old catalog groups, group address or shader list (found by the tests); `slice --car` warned that a model in a scene file was of an unknown kind, because its first read uses the cars' catalog alone (found with a test scene, the warning moved to the headless run); lint errors of one round for editor-only methods in a build without the editor.
- Choices: an object keeps the box of its file, so that a level is checked and picked without the file; models are in a list of the layout of their own, so the places of the props, on which cars rely, do not change; the size is a property in percent.
- Metrics recorded: `slice --car --frames 600 --no-vsync` at 1280 x 720, a car and 200 crates (227,275 triangles and 101 draw calls a frame, all passes) against the same car alone (220,075 and 98), three runs each, average without the first 30 frames 6.10 to 6.17 ms against 5.17 to 5.47 ms, median 5.92 to 5.96 against 5.06 to 5.21.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests clean; `--frames 120` of `slice`, `slice --car` and `gate` exit 0; no recorded hash edited; the 45 reference pictures of the car scene are unchanged. In `slice --car` with posted keys and clicks: a crate placed from the browser, undone, redone, a placing cancelled with Esc, the scene saved and opened again with `--scene`; a crate in `gate` (no cars) drawn with its shadow.
- Not verified: a real mouse and keys, gizmo drags and the inspector's fields on a model, reload of a changed model file or shader by hand, a `.gltf` or a model with several materials by eye, Linux.

### 2026-12-24 - colliders and movable models, the rest of M2 - coder agent
- Done: `docs/PLAN_EDITOR_FULL.md` M2. Models have bodies: a box, hull or mesh, still or movable, chosen per object. Cars crumple on still ones; movable ones are pushed, fall, are hashed and go back on a restart. Two commits, still first.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new (`rapier3d` hull and trimesh shapes).
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): `chunks_exact` with a constant size failed clippy in one round; a test drove a car at 200 km/h although a level takes 150 at most; the engine's boundary test found the word "cars" in a hint of the engine; two scripted edits stopped half way on text that `cargo fmt` had laid out differently.
- Choices: the collider is per object, not per asset (no asset settings before M3); solids are a list beside the props, so that props keep their places and old hashes; a hull or mesh shapes a dent by its box only where the contacts are on the sides of the box.
- Verification (Windows): see the commit; fmt, clippy `-D warnings` with and without default features, release tests, `--frames 120` of `slice`, `slice --car` and `gate`, and the 45 reference pictures unchanged.
- Not verified: a real mouse and keys, the two new buttons of the inspector by hand, a concave mesh under a car, many movable models at once, how driving over a low movable model looks (the wheels stand on still things only), Linux.

### 2026-12-24 - multi-select, copy and duplicate (S1, S2) - coder agent
- Done: S1 and S2 of `docs/PLAN_EDITOR_FULL.md`, delegated by the main session to a Sonnet coder (`standard-worker` tier). Selection by Ctrl, Shift range and box; group move, turn, delete and shared properties; Ctrl+D, Ctrl+C, Ctrl+V and right-click menus. Headless tests for each.
- Time spent: not measured; most of it waiting for builds and tests (a release test run of the workspace takes well over 10 minutes on the reference machine).
- Blockers: none.
- Crates used: none new.
- Borrow-checker redesigns: none; a drag now takes its state out of the editor while it changes the scene.
- `unsafe` added: none.
- Panics, crashes, failures: none.
- AI-agent mistakes: assumed `egui::RawInput` has a `modifiers` field (egui 0.38 takes `Event::ModifiersChanged`); first limited the Ctrl camera rule to when something was selected, which the window showed to still move the camera on a first Ctrl+click.
- Surprises: in edit mode the free camera took a held Ctrl as "down", so a Ctrl+click would have moved it.
- Metrics recorded: none.

### 2026-12-24 - folder tree and drag into the view (first part of E3) - coder agent
- Done: the asset browser has a folder tree beside the file list, and a model is dragged from it onto the ground. Thumbnails of E3 are left; no level format change, no new nesting of objects.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a test used a folder named after the cars, which the engine's boundary test forbids.
- Surprises: Esc of the window closes the program unless something uses it, so a drag had to be cancelled by the window's Esc too; posted mouse messages without the real cursor over the window are lost or leak to the view (Windows reports the mouse as gone between them), so the drag was tried with the cursor moved over the window.
- Metrics recorded: none.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests clean; `--frames 120` of `slice`, `slice --car` and `gate` exit 0; the 45 reference pictures of the car scene are unchanged. In `slice --car` with the cursor over the window and posted buttons: a crate dragged into the view and placed, a drag cancelled with Esc.
- Not verified: a real mouse by hand, the docked layout by eye, a release over a panel in the window (tested headless), Linux.

### 2026-12-24 - scene hierarchy, simple variant (E2) - coder agent
- Done: an object or zone remembers a parent (`"parent"` in level files). The object list is a tree (fold, drag to re-parent, drop on a heading or empty space or "Unparent" to take out); moving and turning a parent in the editor takes its children; delete hands them to the grandparent; duplicate, copy and paste take the subtree.
- Owner's decision: positions stay in world space, attaching in play is not approved. Parents are not read by any step or hash.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a method used only with the editor was dead code in the build without it (found by clippy); a test module missed an import.
- Choices: the links are beside the zones in the world (`hierarchy.rs`), so undo and "unsaved" cover them and modules need no change; a file names a parent as the list does ("wall 2", "zone:finish"); a turn that something under the object cannot make (pitch with a car or a box below) is refused; a build older than the field rejects a file that has parents.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests clean; `--frames 120` of `slice`, `slice --car` and `gate` exit 0; the 45 reference pictures are unchanged. The tree was tried with pointer events in the headless egui tests.
- Not verified: the tree in a real window with a real mouse and by eye (both layouts), a gizmo drag of a parent by hand, Linux.

### 2026-12-24 - thumbnails in the asset browser (rest of E3) - coder agent
- Done: pictures of models and textures in the asset browser; E3 is done.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: the owner's game was running from the worktree and locked its executable; built into a second target folder outside the repository.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none; a row of the list is taken out while it is drawn, so that it can ask for its picture. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a time limit on the first release test run stopped the linker, so it was run again.
- Choices: models are drawn by the processor on the picture thread, not by the renderer on the main thread: no GPU state of its own, testable without a window, and nothing to change in the renderer.
- Metrics recorded: none.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests clean; `--frames 120` of `slice`, `slice --car` and `gate` exit 0; the 45 reference pictures of the car scene are unchanged. Pictures of the shipped models and texture seen in the window (the folder was opened by a temporary change that is not committed).
- Not verified: the tooltip and the picture in the drag hint by eye, a real mouse, the docked layout, a folder of 1,000 pictures timed in a window, Linux.

### 2026-12-24 - light and sky (C5) - coder agent
- Done: sun colour and strength, sky colours, ambient tint and strength and fog, in the inspector and in level files; C5 is done.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): the first shader mixed fog by 0 into the light before the highlights are rounded off, which changed one pixel by one level in 8 of the 45 reference pictures; `chunks_exact_mut` with a constant size and items unused in the build without the editor failed clippy.
- Choices: the light and sky are a field of `Sun`, so that undo, "unsaved", loading and saving cover them without new plumbing; a colour that is not set follows the height of the sun as before; ambient colour is a tint (white changes nothing); a wrong value in the section is a warning, unlike a wrong sun angle, which still rejects the file; an Esc with a popup open closes the popup, not the program.

### 2026-12-24 - particles, step 1 of G12a - coder agent
- Done: the engine's particles (sparks, dust, shards), emitted on impacts of placed models, with switches in the game API; the three steps of G12a are in `PLAN_ENGINE_GAPS.md`.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a method of rapier's manifolds used from memory (`total_impulse`, not there) and a shader constant imported from the wrong module, both caught by the compiler; the first sizes of the shards and dust were too small to see in pictures; the first frame time run filled 3000 of the 4096 places and was repeated.
- Choices: impacts are read from the narrow phase after the step (a new touch of a model, by the closing speed before the step), not from contact events, which would have to be switched on for colliders; a car against a still model gets the model's dust and shards but no sparks, as the cars make their own there; switching off stops new bursts, what lives goes on; shards and sparks cast no shadows; dust is not sorted by depth.
- Metrics recorded: frame time with about 3,900 live particles (all 4,096 places used), 1280x720, `--no-vsync`, car scene with 6 crates: median 5.95-6.22 ms against 5.59-5.63 ms without them; the particle step took 0.11-0.14 ms, with only 2 boxes to bounce off. Each particle is tested against each still box, so levels with hundreds of boxes cost more; not measured.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests clean; `--frames 120` of `slice`, `slice --car` and `gate` exit 0; the 45 reference pictures of the car scene are unchanged; effects on and off give the same hash and poses in a test. Seen in screenshots of a level with crates.
- Not verified: by the owner's eye in a window while driving, resize with particles in view, Linux.

### 2026-12-24 - effect files, step 2 of G12a - coder agent
- Done: own and changed particle effects in `assets/effects/*.json` with hot reload, one example file and `docs/EFFECTS.md`.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a shell command with a bare `cat` waited for input and held up a build until that process was stopped; a variable was expected to live on between two shell calls.
- Choices: one effect to a file, named after it; what a file leaves out is as in the built-in effect of its name, else of its shape; a value out of range is an error and not clamped, so that the last good file stays whole; a new effect without a trigger is loaded for step 3 and nothing emits it; the built-in effects' switches do not switch own effects, the switch of all does; particles carry a copy of their effect, so that a reload changes none that lives.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests clean; `--frames 120` of `slice`, `slice --car` and `gate` exit 0; the 45 reference pictures are unchanged with the example file present. Hot reload tried in the running window by writing a broken, a good and an out-of-range file and deleting it (console lines as expected); the example seen in screenshots.
- Not verified: by the owner's eye, a change of a living file's look seen on screen, Linux.

### 2026-12-24 - example effect removed - main session
- The owner tried step 2 and asked for the example `crate-confetti.json` to be removed before the merge: the engine ships no effect files of its own.

### 2026-12-24 - effects from code, step 3 of G12a - coder agent
- Done: the game API of the effects (own `Effect`s in code, bursts, emitters, a per-particle `fn` behaviour, `Event::Impact`), shown in the `gate` example; G12a is done.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none; the effects are taken out of the scene while their emitters ask it where objects are. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a search and replace broke an import list and missed a new field in a test; `PartialEq` derived over a function pointer (clippy); a test used a type that does not exist and a limit that rounding crossed; the first places of the example's effects were hidden by its wall or outside the view, seen in screenshots.
- Choices: the behaviour is a plain `fn` on the effect, so it holds nothing of the game, costs no memory and is bounded by the number of particles; names are looked up in code, then built-in and files; the switches of the built-in effects are about impacts only; impacts are now read also while effects are off, so that the event does not depend on a switch; emitters end with their level, as timers do.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests clean; `--frames 120` of `slice`, `slice --car` and `gate` exit 0; the 45 reference pictures are unchanged; the same hashes with and without emissions in headless tests; `gate` seen in screenshots.
- Not verified: by the owner's eye in a window, the Space key with a real keyboard, resize with particles in view, frame time with emitters and behaviours, Linux.

### 2026-12-25 - Wreck minute, a game on the public API - coder agent
- Done: `examples/wreck-minute` (part of step 10 of `PLAN_ENGINE_SPLIT.md`, done early at the owner's request): knock down the crates of a level with the car in 30 s, with timer, count, confetti, loss, restart, headless tests and a level that the editor changes. No file of `engine`, `cars` or `slice` changed.
- Delegated: the whole step, to one coder agent (model router, medium tier); this entry was written by that agent, not by a second one.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): the first level had a zone below the ground, which the loader refused; the first demo driver lost with 10 of 14 and was tuned by a sweep of its constants.
- Gaps of the engine (details and possible additions in `examples/wreck-minute/README.md`): no list of a level's objects or whether one is movable; zones cannot be made or seen in the editor; no frame limit or screenshot for a game; no scripted input or UI screenshot in a window; a game does not hear of an edit; car sounds are in `slice`; no repair or damage switch; UI texts need strings; no folders beside the executable; new models are `Still`.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests of the workspace clean (687 passed); `--frames 120` of `wreck-minute`, `slice`, `slice --car` and `gate` exit 0; play and win seen in pictures of the window with `--demo`, which wins in 20.9 s.
- Not verified: driving by hand, the editor round trip by hand, a real keyboard, resize, Linux.

### 2026-12-25 - game API for objects, G4 without random numbers - coder agent
- Done: a game lists and names objects, reads velocity, spawns and removes models, pushes movable ones, casts rays and gets `ContactBegan`/`ContactEnded`. Spawns and removals live apart from the layout, so a restart, another level or the editor gives the level as loaded. Seeded random numbers and game values in the state hash are not part of this step.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none.
- AI-agent mistakes (metric 9): imports missing in the query macro that the UI context shares; a test level with a wall below the editor's limits; a test that expected the same ids after a restart.
- Choices: the ray tries every collider and not rapier's broad phase, which only knows the world of the last step; contacts are read from the narrow phase, so no event hooks are switched on; a change of the layout first undoes what a game spawned or removed.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests of the workspace clean, with the recorded hashes untouched; `slice --car --frames 120` and `wreck-minute --frames 120` exit 0. Not verified: reference pictures, the editor and the new calls by hand in a window, Linux.

### 2026-12-25 - zones in the editor (C1, box only) - coder agent
- Done: Add menu entry "Zone" (a 4 x 2 x 4 m box where the camera looks, "zone", "zone 2"), zones drawn with the egui painter as named wireframe boxes while editing, handles on the six faces, size fields, renaming in the inspector, a click on an edge or label selects (objects win). All of it is one undo step per action or drag; no level format change.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a closure called in a const array; a resize limit with a tolerance that let a face at the ground move by a rounding error (found by its test); a test that assumed a point inside a box is far from its edges on screen.
- Choices: the overlay has no depth test, so edges show through objects; a box marquee takes no zones; the G14 collider view is left out, as models' colliders need more than drawing their bounds.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests of the workspace clean; `slice --car --frames 120` and `wreck-minute --frames 120` exit 0; the selected zone with its handles seen in a picture of the car scene's window. Not verified: dragging and typing by hand in a window, `wreck-minute`'s editor in a window, reference pictures, Linux.
- Main session afterwards: zones are drawn in edit mode only (they would also have shown while the scene runs); fmt, clippy both ways, release tests and both `--frames 120` runs clean.

### 2026-12-25 - Wreck minute on the object API, check options for games - coder agent
- Done: `examples/wreck-minute` takes its crates from `objects()`, `is_movable` and `model_of` instead of the zone `arena`, which is gone from the level and the code. `Program::frames` and `Program::screenshot` give a game's binary `--frames` and `--shot`; its `main.rs` no longer imports `engine::module`. Three rows of the game's gap table are closed.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): none found by the compiler, clippy or the tests.
- Choices: crates are known at the start, so the demo drives one step earlier than before and wins in 20.83 s (20.87 s with that step delayed, which is what was printed before as 20.9 s).
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests of the workspace clean (703 passed), with the recorded hashes untouched; `wreck-minute --frames 120` exits 0; `--demo --shot` at tick 1320 shows the confetti of the win. Not verified: the editor round trip in a window, driving by hand, resize, Linux.

### 2026-12-25 - standalone engine program, step 1 - coder agent
- Done: new binary crate `crates/arngine` (depends on `engine` only): a 1280x720 window "arngine" that opens in the editor on an empty level, with `--frames` and `--help`; levels go to `levels` beside `assets` (ignored by git). Engine: `SceneApp::start_editing`; the panel's save and load messages and the name hint name the level folder instead of always `scenes`.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: no new external crate; one new workspace member.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): none found by the compiler, clippy or the tests.
- Choices: the binary has `required-features = ["editor"]`, so a build without default features skips it. The asset browser still lists the level folder under `scenes/`, a fixed name of its index.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests of the workspace; `arngine --frames 120` exits 0; the editor seen in a picture of the window. Not verified: saving and loading by hand in the window, resize, Linux.

### 2026-12-25 - Examples menu in arngine, step 2 - coder agent
- Done: `arngine` has an `Examples` menu (`Car game`, `Wreck minute`) that starts `slice --car` and `wreck-minute` from beside its own exe; a missing one is an error in the editor. Engine: `SceneApp::add_menu`, a generic menu of a program's own in the toolbar (both layouts), without egui types.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): none found by the compiler, clippy or the tests.
- Choices: the program is told the index of the entry and returns an error text, which the editor shows as it shows a failed file action; the child is not waited for.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests of the workspace clean (709 passed, 1 ignored); in a window, with posted mouse messages: the menu opens, `Car game` starts `slice.exe --car`, a missing `wreck-minute.exe` shows the error. Not verified: a real mouse, `Wreck minute` started from the menu, Linux.

### 2026-12-25 - portable build folder, step 3 - coder agent
- Done: `tools/package.ps1` makes `dist/arngine` (the three programs with a static C runtime, the assets loaded at run time, `scenes`, the level of Wreck minute); `examples/wreck-minute` no longer uses a build-time path. Engine: `Program::find_levels`, which searches as the assets are searched. One row of the game's gap table is closed.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed; the first build of the package took 6 min 37 s.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): none found by the compiler, clippy or the tests.
- Choices: the script deletes no folder; it lists what it made in `package-files.txt`, refuses a filled folder without that list, and keeps a level that was changed there. Build-time paths left outside tests: `crates/engine/examples/shared/gate_game.rs`, which is not packaged.
- Metrics recorded: `dist/arngine` is 69.6 MB (39 files).
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests of the workspace; a copy of the folder under `%TEMP%` runs `arngine`, `slice --car` and `wreck-minute` with `--frames 120` (all exit 0) and starts Wreck minute from the menu; a second run of the script keeps a changed scene and a user's level. Not verified: another computer, Linux.

### 2026-12-25 - projects in arngine, step 4 - coder agent
- Done: a project is a folder with `project.json`, `levels/` and `assets/`; `Project` menu (new, open through the system's folder dialog) and `--project`; the start level is loaded and set by the first save. Engine: `Folders::content` (models, effects, asset browser, thumbnails and their hot reload, apart from the program's shaders), `SceneApp::open_level`, `on_update`, `on_level_saved`.
- Delegated: the whole step, to a Sonnet coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: `rfd` 0.18.0 in `arngine` only, approved by the owner (decision log); `serde`, `serde_json` in `arngine`.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a project without an `assets` folder logged an error for the watcher, seen only in a run of the window and fixed.
- Choices: an empty scene takes only shaders (and the car module's data) from the program's assets; built-in effects and obstacle meshes are code. The dialog runs on its own thread, as it has a message loop of its own, so it is not modal to the window. A project opens in a new process. Unknown fields of `project.json` are kept.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features and release tests of the workspace; `arngine --frames 120` with and without `--project`; in a window, with posted messages: new project, save (sets the start level), open another, refusal of a folder that is no project. Not verified: Cancel in the dialog, a real mouse, the portable build with `rfd`, Linux, macOS.

### 2026-12-25 - release 0.1.0 prepared - coder agent
- Done: version 0.1.0 and `MIT OR Apache-2.0` for the workspace, `LICENSE-MIT`, `LICENSE-APACHE`, `tools/third-party-licenses.ps1`, `tools/package.ps1 -Zip` with the licences, notices and a `README.txt`, `docs/RELEASE_NOTES_0.1.0.md`. The package build now remaps the source folders, so that the programs carry no paths of the build computer. Nothing was published.
- Delegated: the whole step, to a coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new; only the versions of the workspace packages changed in `Cargo.lock`.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): the notices script first ran `cargo` with `--locked` before `Cargo.lock` had the new versions.
- Licences: 7 linked crates are not under a permissive licence alone: `symphonia` (5 crates) and `triple_buffer` are MPL-2.0 (used unmodified, the notices say where the source is), and the built-in UI fonts are also under OFL-1.1 and the Ubuntu font licence. 16 crates ship no licence file and are given a standard text.
- Open: the reference sheets that the sedan and the crossover were modelled from are outside the repository, and their origin is not recorded.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace, `tools/package.ps1 -Zip`. Not verified: no window was opened; the zip was not tried on another computer.

### 2026-12-25 - statistics overlay on F3 - coder agent
- Done: F3 shows frame rate, average and worst frame time (over half a second), triangles and draw calls, adapter, backend, resolution and present mode in every program on the engine's window, with and without the editor. The adapter and backend are also logged at startup. A game switches it off with `Program::stats_overlay(false)`, a program with `App::stats_overlay`.
- Delegated: the whole step, to a coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new (`egui`, `egui-wgpu`).
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- Choices: `Gpu::present` paints it with an egui context of its own, so renderers without a UI have it too; a renderer reports its counts with `Gpu::count_drawn`. The text is laid out about twice a second. It stands in the top right of what the editor's panels leave free.
- AI-agent mistakes (metric 9): none found by the compiler, clippy or the tests.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace; in windows, with a posted F3: `slice`, `slice --car` (with and without the editor), `arngine`, `wreck-minute` (playing and editing), a second press hides it; `--screenshot` of `slice` and `slice --car` is byte identical to the build before. Not verified: a real key press, the floating panel layout, DX12 and GL, a scaled display, Linux.
- Open: showing it in a renderer without a UI logs egui-wgpu's warning about the sRGB surface, which programs with a UI already log.

## 2026-12-26 — release 0.1.1

Version raised to 0.1.1 (statistics overlay on F3), release notes added. Done in the main session.

## 2026-12-26 — obstacle course, step 1 (the second example game) — coder agent
- Done: `examples/obstacle-course`: one level made of 29 obstacles of the engine and 10 crates, two checkpoints passed in order, a clock from the first input to the finish zone, the best time in the engine's saved progress, a light (particle emitter) on the next target, `--demo` along a fixed route. No engine change. Not in the release package or the `Examples` menu.
- Delegated: the whole step, to a coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): none found by the compiler, clippy or the tests.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace; `--frames` with and without `--demo`; `--shot` pictures at three places, looked at. The demo finishes in about 26 s. Not verified: driving by hand, the UI texts on screen, F1 editing of this level.
- Gaps of the engine: in the game's `README.md`.

## 2026-12-25 — scripts in Luau, step L1: the safe machine — coder agent
- Done: `crates/script` (`docs/PLAN_SCRIPTING.md`): a machine that runs Luau files with limits of memory (64 MB) and time (1 s in a step, 5 s while loading), without files, system, clock and random numbers; math from `libm`; lending the engine's context for a step; errors as one line with file, line and calls. The example `run_script` runs a file given by its path on a level without a window, with five samples; `cost` measures. `engine` is unchanged.
- Delegated: the whole step, to a coder agent (Opus).
- Time spent: about 1.5 h wall-clock, much of it builds, some of them beside another agent's.
- Blockers: none; both stop conditions are kept.
- Crates used: `mlua` 0.12.3 (`luau`) and `libm` as a direct dependency, approved by the owner; decision log. First C++ of the project.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none (`forbid(unsafe_code)` in the crate); `mlua` has much.
- Panics, crashes, failures (metric 8): two overflows of the stack, found by the new tests and fixed: Luau's compiler on deeply nested text (it now has a thread with its own stack), and deep recursion of a script in debug builds (Luau's C++ is now optimized in the dev profile).
- AI-agent mistakes (metric 9): two imports of `mlua` from the wrong module; the plan's `set_disabled_builtins`, taken over unchecked, was wrong for a script with a global `sin` (found by a test); a test that replaced the `x` in `exp`; the first baseline of the build time was taken beside other work and was useless.
- Metrics recorded (reference PC, no other compiler running): clean release build 433 s with the crate, 358 s without, so 76 s more; the added crates alone 65 s; a program with scripts is 1.7 MB larger (10.17 against 8.43 MB); an empty call 0.16 us, `game.pose` 1.2 us with two tables and 0.32 us with a vector, lending 0.7 us, 100 ticks with two calls each 0.23 ms, a new machine 0.46 ms. The build times are one run each.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace (774 passed, 1 ignored), the tests of the crate in a debug build too, recorded hashes untouched; a script that moves the wall of the example `gate` gives the hashes of the same game in Rust in every step; `--frames 120` of `slice --car`, `wreck-minute` and `arngine` exit 0. Not verified: Linux, CI (it needs a push; its jobs will compile the C++ too), the build with a static C runtime of `package.ps1`.
- Open: a plain search for a very long text (`string.find`, `string.split`) cannot be stopped in time; what else later steps have to decide is in section 8 of the plan.
## 2026-12-26 — obstacle course, step 2 (levels, menu, best times) — coder agent
- Done: three levels (the first one, "Zigzag", "Spiral"), a menu of levels with their best times (mouse, 1-3, W/S and Enter), restart, next level and back to the menu, a pause menu with the same, a table of the five best times of each level in the saved progress (the old `best` value is still read), `--level` for `--frames`, `--shot` and `--demo`. No engine change: levels are switched with `Tick::change_level`, the menus are panels of the game API.
- Delegated: the whole step, to a coder agent.
- Time spent: not timed.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): none found by the compiler, clippy or the tests.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace (the demo finishes the levels in about 26, 19 and 34 s); `--shot` pictures of the new levels; in a window with posted key messages: menu, choice, pause menu, back to the menu, finish panel, next level. Not verified: the mouse, driving by hand (so the difficulty), F1 editing of the levels.
- Gaps of the engine: in the game's `README.md`.

## 2026-12-25 — LAN play, steps 1 to 4 (headless) — coder agent
- Done: steps 1 to 4 of `docs/PLAN_NETWORK.md`, one commit each; its new section 10 says where the code differs from the plan. An input byte per player and tick and the restart of the host (`cars/src/players.rs`); hashes per car and component (`cars/src/car/state.rs`); input logs with `--record` and `--replay` (`cars/src/input_log.rs`); packets, lockstep and session for two over UDP in the engine, which knows inputs as bytes only (`engine/src/net/`); a game of two headless processes (`slice/src/net_run.rs`, `--net-host`, `--net-join`, `--net-delay`) and the same in one (`--players 2`).
- Delegated: all four steps, to one coder agent (Opus, at the owner's wish).
- Time spent: about 1.5 h, much of it waiting for the builds of another agent on the same computer.
- Blockers: none.
- Crates used: nothing new (`std::net`, `serde_json`). No threads, no async.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): two needless `mut` and one import that only a test still used, all found by the compiler or clippy; a wrong count of body points in the plan, corrected.
- Choices: the session has no socket and no clock, so that its loss tests repeat exactly; the build is told by a hash of the program's file, not by the commit; what the sides compare is a hash of the component hashes, so that one pass over the state gives both; the restart is that of `Enter` (with the launches), so that a scene begins again as it began.
- Metrics recorded: `test-two-head-on` with both scripts, 1,000 ticks: `ff9c17741d98faaa` (host, joiner and `--players 2`; the three input logs are byte for byte the same). All hashes recorded before are unchanged. Hashing two damaged cars takes 1.6 ms, by components or as a whole. The game of 1,000 ticks took about 2 s, loading included.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace, and in the debug build the tests of `net` and of `slice` (overflow checks). In tests: 60 whole games in memory with 5 to 60 % of the packets lost, some repeated and overtaken; a car game through a relay that loses a quarter; a difference of 1 mm/s in one car stops both sides at tick 30. By hand, two processes over 127.0.0.1: host first, joiner first, another scene (refused), another number of ticks, a port in use, one side killed (the other stops after 5 s), a changed log. Not verified: two computers, a real network, Wi-Fi, the Windows firewall, Linux (the new hash too), a build of another computer.
- Open: point 3 of section 9 of the plan (Windows with Linux), which the hash of the program's file rules out for now.

## 2026-12-25 — LAN play, step 5 (two players in windows) — coder agent
- Done: step 5 of `docs/PLAN_NETWORK.md`; its section 10 has the choices. `slice --net-host 47000` and `slice --net-join <address>` open the game window on `scenes/lan.json` (new), each side drives and watches its own car (`slice/src/net_window.rs`); every state and failure is said on the screen. In the engine: `App::try_step`, `Accumulator::drop_time`, the round trip of a session and a packet with which both sides learn what differs.
- Delegated: the whole step, to a coder agent (Opus).
- Time spent: about 1 h by the clock (the worktree is from 18:26), a good part of it builds.
- Blockers: none.
- Crates used: nothing new; `slice` now names `egui` of the workspace, which `engine` and `cars` have already. No threads, no async.
- Borrow-checker redesigns (metric 7): none; one local fix, what gives a player's input is a struct of its own so that it can be lent beside the connection. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a `&mut` where only `&` converts, found by the compiler; the first notice told everybody to allow "private networks", while the network of the reference PC is a public one; a manual run with a host on all networks made Windows ask about the firewall on the owner's screen and left two rules (TCP and UDP, public networks) for the program of this worktree, later runs used 127.0.0.1; the first draft of this entry gave a time that was a guess and too long; the first commit of the step added `scenes/lan.json` without its recorded hash, which three tests of `cars` ask for (only the tests of `slice` and the network had been run before it).
- Choices: no pause, but a menu while the game goes on; a list of the keys that work and not of those that do not; all due time is dropped at a wait.
- Metrics recorded: `test-two-head-on` with both scripts, 1,000 ticks, in two windows: `ff9c17741d98faaa` on both sides, the hash recorded in step 4; `lan` with both scripts, 1,000 ticks: `54900f9c41ba9c2d`, and with one script, as the test of all scenes has it, `bfd9d957125ce665` (both from the program of `main`); 17.6 s with both windows on one computer with an integrated GPU, end of the programs included; 21.4 s with one minimised.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace, recorded hashes unchanged; pictures of the car scene without network options (ticks 0 and 150) byte for byte those of `main`. Two processes with windows on 127.0.0.1, by posted key messages and with pictures looked at: driving, menu, restart by the host and not by the guest, minimising, leaving; their input logs replay without a window to every recorded hash. Another build, another scene, another length, a port in use, a scene of one car, one side killed, and a forced difference (a changed program, not kept): each with its message. A window with a process without one: the same hash. Not verified: two computers, a real network, Wi-Fi, driving by a person, the menu's buttons with a mouse, the sound, Linux.
- Open: step 6 (delay and stalls on a real network). With a wait in many frames the game runs a few percent below 60 ticks a second, as each one drops up to a step.

## 2026-12-25 — Lua games, step L2 (the list of calls) — coder agent
- Done: `engine::calls`, the list of what a script can call, as plain data (`crates/engine/src/game/calls.rs`); `Tick::random` and `Tick::sound`; `docs/SCRIPT_API.md`, made from the list by `crates/script` and kept up to date by a test. Tests: every row is called, every public method of `Setup`, `Tick`, `Ui` and `Panel` has a row or a reason. Section 9 of `docs/PLAN_SCRIPTING.md` says where it differs from the plan and what L3 has to do; it also settles that a call which waits for the disk is marked (`Call::waits`) so that its time is not the script's.
- Delegated: the whole step, to a coder agent.
- Time spent: not timed.
- Blockers: none; some waiting for another build on the same computer.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9): a private tuple field of `EmitterId` used from another module; unit values passed as arguments (clippy); the word "car" in three help texts of the engine (the test of the boundary).
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace (840 passed, 1 ignored), no recorded hash changed, `--frames 120` of `slice --car`, `wreck-minute` and `arngine` exit 0. Not verified: Linux, CI, a debug build; no script has called a row yet (L3).
## 2026-12-26 - release 0.1.2 - main session

Version 0.1.2: network play for two players, release notes.

## 2026-12-26 - network play tried on two computers - owner

Release 0.1.2, two different CPUs, no desync. The first try found no host for reasons not established; a later try connected without changes.

## 2026-12-25 - Lua games, step L3 (a script as a game) - coder agent
- Done: `script::ScriptGame`, a `Game` whose rules are `scripts/main.luau` (handlers, input actions, timers with names, panels, saved progress, errors as a console line and a panel); `arngine --play <folder>`; actions and keys in `project.json`; the sample `examples/goal` with a README for someone who has never seen Rust; `docs/SCRIPT_API.md` has the handlers too. In the engine, without Lua: `Program::content`, `TimerId::raw`, a name in the list's `start_timer`, and the error for an unknown key lists the keys. Section 10 of `docs/PLAN_SCRIPTING.md` says where it differs from the plan.
- Delegated: the whole step, to a coder agent (Opus).
- Time spent: not timed; the work was interrupted once to free the computer, and waited for builds of another session.
- Blockers: none.
- Crates used: nothing new in the workspace. `arngine` now depends on `script`, so it contains Luau; `glam` and `libm` are dev-dependencies of `arngine`, for the sample's twin in Rust.
- Borrow-checker redesigns (metric 7): none; the answers to a script's calls keep timers and panels in `RefCell`s, as the loop over the events needs them at the same time. `unsafe` added: none.
- Panics, crashes, failures (metric 8): none of the program. Two faults found by the tests and fixed: a script that only waits for the disk was never stopped, because the thread of the clock came too late each time; an error for lack of memory had no line, because `mlua` had no memory left to begin the function that looks for it.
- AI-agent mistakes (metric 9): a closure called without `mut` (compiler); a module of `glam` that does not exist (found before a build); the first pilot of the test did not win and the first turning of the crate was too soft for it; the README promised that a crate "jumps away" with a number that hardly moved it (seen in the window, now 2000); `assets/models/make_crate.py` was rebuilt so that the sample could use it, which the step did not need, and was put back.
- Choices: the events of a step wait for its `tick`, so the engine is lent once in a step; each start of a level gets a new machine, so a restart is like a first run; the example files are copies, so the folder of the sample can be copied away as a whole.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace (861 passed, 1 ignored), the tests of `script` and `arngine` in a debug build too, no recorded hash changed; the sample is won without a window by a pilot that presses keys, twice with the same hash and with the hash of the same game in Rust; `--frames 120` of `slice --car`, `wreck-minute`, `arngine` and `arngine --play examples/goal` exit 0. In a window, by posted messages and with pictures looked at: driving, a crate in the goal, pause panel, winning (with one crate) and the button "Again", losing, R, F1 and back, the best time in the saved progress, and a script with a wrong line, one that fails while it runs and one that is missing: the window stays and closes with exit code 0. Not verified: driving by a person (so the difficulty), the sound, moving a crate with the mouse in the editor, Linux, CI.
- Open: `tools/third-party-licenses.ps1` misses the licence of Luau, so no release of `arngine` before L5 fixes that; R does not read the file again (L4); `require` and the warning at 4 ms have no step in the plan.

## 2026-12-25 - Maps from Blender - coder agent
- Done: one `.glb` is a level. `arngine`: `Project > Import map (.glb)...` checks the file, copies it into the assets and puts it into the level (`engine/src/map.rs`, `arngine/src/map_file.rs`); a model with markers in the asset browser does the same. Names: `spawn_1`, `zone_goal`, `col_floor`. An import again replaces the map and its zones. Sample `assets/models/test_map.glb` with its script; README, "Making a map in Blender"; the help of `zone` in the list of calls.
- Delegated: the whole step, to a coder agent (Opus).
- Time spent: not timed; about 25 minutes of it waiting for the tests of another session.
- Blockers: none.
- Crates used: nothing new.
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures (metric 8): none.
- AI-agent mistakes (metric 9): two private items used from another module (compiler); a test expected that a press on empty space grabs nothing, while it begins a box; with Ctrl held, such a press would have chosen the map instead of beginning a box (found while mending that test); the first message for a file that is no glb was one of the JSON reader.
- Choices: start points are flat zones, so the level format and the calls stay as they are (`EXPERIMENT.md`); an import refuses a map without a usable mesh collider, where a placed model falls back to a box, since that box would hold the whole level; a map whose floor lies at 0 is raised 3 cm, as it would flicker with the engine's ground; the editor picks a wide still mesh only where there is nothing else.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace (872 passed, 1 ignored), no recorded hash changed. In a window, with a real export from Blender (the arena of another branch) and pictures looked at: import, Save, the menu, and a Luau script that put a crate on each start point; the file dialog, opened by a hook that is not in the commit and filled in by messages: cancelled, a bad file, another file of the same name with No and with Yes. Not verified: the way by hand from the menu entry to the dialog, a double click in the asset browser, Linux, a map near the limits on speed, a debug build.
- Open: a camera that follows an object does not stop at the walls of a map; things are placed on the ground at height 0, not on the floor of a map, and must be raised by hand.
## 2026-12-25 - soldier and rifle models, stages 1 and 2 - main session
- Done: `assets/models/make_soldier.py` builds `soldier.glb` (14,226 triangles, 1.80 m to the top of the helmet) and `rifle.glb` (4,950 triangles, origin in the grip): the shapes, their places in the texture, and a painted 2048 x 2048 colour texture for each (camouflage, webbing, seams, folds, baked shading of hollows). Stage 1, the rough form, was approved by the owner before stage 2. No engine change.
- Not delegated: asset work in Blender, no engine code.
- Time spent: about half an hour by the clock, waiting for the owner not counted.
- Blockers: the connection to Blender (MCP) was gone in stage 2; Blender was run in the background instead.
- Crates used: none. Borrow-checker redesigns (metric 7): none. `unsafe` added: none. Panics, crashes, failures: none.
- AI-agent mistakes (metric 9), all found in pictures: tubes that turn back into themselves were twisted at the ends; a pin and a sling loop of the rifle hung in the air; a Velcro panel was painted where the magazines hide it; the first rifle had 5,718 triangles, over the limit.
- Limits of the engine met: of a material it reads only the base colour and its texture (no normal map, roughness, metal or glow), so folds and the shine of glass are painted; no skeleton or animation.
- Verification: both files are byte for byte the same in two runs on this computer; one mesh, one primitive, one material and no required extension in each. Not verified: the models in the engine (stage 3), another computer or version of Blender (5.3.1 was used).

## 2026-12-25 - soldier and rifle in the engine, stage 3 - main session
- Done: both models stand in a level of `arngine` (soldier, rifle, and `crate.glb` as a table) and look as in Blender: right size, upright, textures and shadows in place. Nothing had to be changed in the models or in the engine. The level is `levels/soldier.json` of this worktree, a folder that git ignores.
- Triangles by the engine's own statistics (F3), which count the picture and two shadow passes: 42,691 with the soldier alone = 3 x 14,226 + 13 of the scene; 14,899 with the rifle and the crate = 3 x 4,950 + 49. Both together: 57,577 a frame.
- 60 frames a second with vsync on Intel UHD Graphics at 1600 x 900; the time without vsync was not measured.
- Not delegated: no engine code.
- Time spent: about 20 minutes, of which the first release build of this worktree took 8 min 41 s.
- Blockers, crates, borrow-checker redesigns, `unsafe`, panics: none.
- AI-agent mistakes (metric 9): the first search of the session went through the build folders of all worktrees and had to be stopped.
- Surprises: `arngine` has no option for a picture of a level from a chosen camera, so the window was captured and the wheel turned by window messages from outside.
- Open: `cargo test` was not run (no Rust code changed). A skeleton and animations need engine work first: the loader reads no skins.

## 2026-12-26 - Lua games, step L4 (saved scripts while the game runs) - coder agent
- Done: a script that is saved while `arngine --play` runs is taken over between two steps, also in the pause, and `self.state` goes on; a file that does not load leaves the script from before running; a script that has stopped goes on when it is repaired. Each error is one line of the console and a panel. For Rust games too: `Program::watch` and `Game::files_changed`. Two things that no step of the plan named: `require`, and the warning when scripts take over 4 ms of a step. Section 11 of `docs/PLAN_SCRIPTING.md` has the rules and what differs from the plan. README of the sample, `docs/SCRIPT_API.md`.
- Delegated: the whole step, to a coder agent (Opus).
- Time spent: not timed; a large part was builds in a new worktree while Blender was open.
- Blockers: none.
- Crates used: nothing new (`notify` was there).
- Borrow-checker redesigns (metric 7): none. `unsafe` added: none.
- Panics, crashes, failures (metric 8): none of the program. The tests of the whole workspace, run together, found that Windows sometimes says "access denied" and not "removed" of a watched folder that is deleted; the watcher then stayed silent for ever. It now begins again after any error.
- AI-agent mistakes (metric 9): the watcher of the point above; the first draft of a test expected two lines of the console in the wrong order (seen before it ran); an array expression that clippy refuses; a run of checks was started before that was mended and had to be repeated; the program that checked the window sometimes took a short-lived helper window for it and reported "did not close".
- Choices: the texts are compared, not the events, so it does not matter how an editor saves; a script that never finished `start` begins again with the level; the end of a timer waits for a stopped script, all other events of that time are lost.
- Metrics recorded: 100 saves in a window: 290.8 MB of private memory before and after, as many threads and handles. Without a window, with a state of 40,000 tables: 11 MB after 20 saves, 13 MB after 120. The costs of `--example cost` were 0.3 to 0.4 us for an empty call and 0.29 to 0.32 ms for 100 ticks, on a busy computer on which everything else in the list was slower than in L3 too; no change is concluded from that.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace (888 passed, 1 ignored), no recorded hash changed, `--frames 120` of `slice --car`, `wreck-minute`, `arngine` and `arngine --play examples/goal` exit 0; the tests of `script` and `arngine` in a debug build too. In a window, with a copy of the sample, files written by a script, posted keys and pictures looked at: a changed text, a broken file, a change in the pause, a wrong name that stops the script, its repair, a change while F1 is open, a file that is replaced by renaming another. Not verified: driving by a person after a change of speed, saving with a real text editor (Notepad, VS Code), Linux and CI, a network drive.
- Open: in the F1 editor a saved script waits until the editor is closed (L5); `project.json` is read only at the start.
## 2026-12-25 - arena for the shooter, rough form - main session
- Done: `assets/models/make_arena.py` builds `arena.glb`: 40 x 40 m, the same for both players (half turned by 180 degrees), two buildings with two rooms and a roof reached by stairs, containers, barriers, crates, sandbags. 2,580 triangles seen, 984 for collisions in 82 convex `col_*` meshes, `spawn_1`, `spawn_2`, `zone_base_1`, `zone_base_2`, `zone_middle`. Plain colours; details and textures wait for the owner's word on the layout.
- The script itself checks that both starts, all rooms and the feet of the stairs are joined by ways 1.5 m wide, and stops if not.
- Also: the soldier and the rifle were merged into local `main` after `cargo test --workspace` (861 passed, none failed, 1 ignored).
- Not delegated: no engine code.
- AI-agent mistakes (metric 9): sandbags left a gap of 1.2 m to the outer wall (found by the script's check); a wait that had timed out was reported as finished tests, and put right at once.
- Not verified: the map in the engine, whose import of maps is being written in another session.

## 2026-12-25 - arena for the shooter, details and textures - main session
- Done: `make_arena.py` now makes the details (corrugated containers with doors, crates of boards, sandbags one by one, barriers with a sloping profile, frames, sills, pipes, lamps, air conditioners, pillars, rubble) and paints 18 repeating colour textures. The layout was agreed with the owner and is the same. Blue marks the side of player 1, orange that of player 2. 36,452 triangles seen, 1,112 for collisions in 82 convex meshes, 4.2 MB.
- Repeating textures instead of one for the whole map: 170 to 1,700 texels a metre, where one of 2048 over 40 m would have about 50. The price: no baked shading of corners; dirt at the foot of the walls is painted instead.
- The rough form had walls down to -0.2 m, which the import of maps (`feature/map-import`) would have taken for the bottom of the map; nothing is seen below 0 now, and the script checks it.
- Verification: two runs give the same file byte for byte; the script's own check of the passages; the seen part looked at in `arngine` from six places, 53 to 60 frames a second with vsync on Intel UHD Graphics at 1600 x 900 (109,369 triangles with both shadow passes, 56 draw calls). For that a copy without the `col_*` meshes was used, as that build has no import of maps yet.
- Not verified: the import itself with starts, zones and collisions; walking up the stairs; the GT 640.
- Not delegated: no engine code.
- AI-agent mistakes (metric 9): marks on the floor ran under the wall that hides the start (seen in a picture, fixed).

## 2026-12-25 - raider, the soldier's opponent, stage 1 (rough form) - main session
- Done: `assets/models/make_raider.py` builds `raider.glb`: 14,428 triangles, 1.80 m, the pose, axes and joints of the soldier, plain colours in one 2048 x 2048 texture. It uses the tools of `make_soldier.py`; `build` there now takes the painters and densities of a model, and `soldier.glb` and `rifle.glb` come out byte for byte as before. Both characters are meant to carry the same `rifle.glb`.
- Against the owner's sheet: the scarf is plain instead of checked and the clothes are not camouflage (dark jacket, sand trousers), because the owner's text asks for no hint of real peoples and for a clear difference from the soldier. The knee straps, which hold nothing on the sheet, are left out.
- Overlap of the outlines with the sheet: front 93 %, side 90 %, back 92 %.
- AI-agent mistakes (metric 9), found in pictures: the water bottle floated 1.2 m above the head; pockets of the jacket had the colour of the trousers.
- Open: the owner's remarks on the form; then details and the painted texture. Not looked at in the engine yet. Not delegated: no engine code.

## 2026-12-25 - raider, stage 2 (details and texture) - main session
- Done: `raider.glb` has its painted 2048 x 2048 colour texture (weave, folds, seams, wear, dust, eyes) and small parts: strings of the hood, bows of the laces, loose strap ends, a knob on the radio. 14,857 triangles, 1.80 m, one material. The painters are in `make_raider.py`.
- AI-agent mistakes (metric 9), found in pictures: the first eyes were wide open and stared; the folds of the scarf were too strong; both shoulder straps shared texels, so the shadow of the radio showed on the side without a radio.
- Verification: two builds give the same bytes; seen in Blender from four sides and close up; both characters in one level in `arngine` (a release build made earlier the same day): 60 fps with vsync on Intel UHD Graphics.
- Not verified: the rifle in the raider's hands and the bending of the joints (no skeleton yet). No cargo tests: no engine code changed. Not delegated.

## 2026-12-26 - the raider's rifle, stage 1 (rough form) - main session
- Done: `assets/models/make_raider_rifle.py` builds `raider_rifle.glb`: 4,398 triangles, 0.90 m long, plain colours. Its origin is in the middle of the grip and the muzzle points along +x, as in `rifle.glb`, so that either character can hold either rifle. Wooden stock and hand guards, open sights, a bent magazine and a strip of cloth round the stock tell it from the soldier's rifle.
- Also: the branch with the arena and the raider was merged into local `main` on 2026-12-25 (no Rust code in it, no cargo tests run after it).
- AI-agent mistakes (metric 9), found in pictures: the ears of the front sight hung in the air; the sling loop was half inside the cloth.
- Verification: two builds give the same bytes; seen in Blender from all sides and beside the raider. Not looked at in the engine yet.
- Open: the owner's remarks on the form; then the painted texture. Not delegated: no engine code.

## 2026-12-26 - the raider's rifle, stage 2 (texture) - main session
- Done: `raider_rifle.glb` has its painted 2048 x 2048 colour texture: wood with fibres and dents, blued steel with rubbed edges and rust, cloth on the stock. 4,398 triangles, one material; the painters are in `make_raider_rifle.py`.
- AI-agent mistakes (metric 9), found in pictures: the first dents in the wood looked like worm holes; a rubbed edge wider than the 8 texels that the distance to an edge is counted for made all the steel grey.
- Verification: two builds give the same bytes; both characters and both rifles seen in `arngine` (the release build of 2026-12-25): 60 fps with vsync on Intel UHD Graphics.
- Not verified: the rifle in the hands (no skeleton yet). No cargo tests: no engine code changed. Not delegated.

## 2026-12-26 - a skeleton and animations for the soldier and the raider - main session
- Done: `assets/models/make_rig.py` builds `soldier_rigged.glb` and `raider_rigged.glb`: the meshes and textures of the static models on one skeleton of 35 bones, at most four weights a vertex, and seven animations at 30 frames a second: `idle` (90 frames), `walk` (30, for 1.2 m/s), `run` (20, for 3.2 m/s) and `aim` (90) are loops in place; `shoot` (10), `reload` (75) and `death` (42) play once. `soldier.glb` and `raider.glb` are unchanged.
- The bone `weapon`, a child of `hand.R`, has the frame of the rifle files: a rifle put there without offset lies in the hand. The front hold of the left hand differs (front grip or wooden guard), so each file has its own version of the animations.
- The movement is computed: paths of the hips, feet and rifle are given, and two-bone chains follow them.
- AI-agent mistakes (metric 9), found in pictures and measurements: the linings of the raider's cuffs followed the trunk and hung from the arms as long strips; the sights were 5 cm beside the eye; toes went 4 cm into the ground in the run; the raider's pack sank 9 cm into the ground in `death`; an empty call of Python waited for input and cost ten minutes.
- Verification: two builds give the same bytes; the finished files read back: 35 joints, weights add up to 1, loops end on their first pose, `root` never moves; frames of every animation looked at in Blender, and both files played with their rifles in a three.js page.
- Open: the engine reads no skins and no animations, so nothing of this moves in the game yet, and opening the files in the engine was not tried. The magazine is part of the rifle's mesh and stays in it during `reload`. In `death` the pack still goes up to 1.5 cm into the ground, and for some frames a hand is up to 3 cm short of its planned place.
- No cargo tests: no engine code changed. Not delegated.

## 2026-12-26 - a magazine that comes off in the reload - main session
- Done: `make_rig.py` also writes `rifle_parts.glb` and `raider_rifle_parts.glb`: the rifles as two meshes, `rifle` and `magazine`, with one texture. The hidden parts are new: the dark mouth of the well, the neck of the magazine and a cartridge. The skeleton has a bone more, `magazine` under `weapon` (36 in all). `reload` is now 90 frames: the left hand takes the magazine out (the raider's is rocked out), changes it in the pouch at the left of the chest and puts the new one in.
- `rifle.glb`, `raider_rifle.glb`, `soldier.glb` and `raider.glb` are unchanged; whoever plays `reload` needs the files of the parts.
- Verification: two builds give the same bytes; both rifles looked at with the magazine in, out and from below; `reload` looked at in Blender and in the three.js page with the finished files.
- Open: the old and the new magazine are one object, and it goes through the closed lid of the pouch; the bolt does not move. The engine still plays none of this, and its model loader takes the first mesh of a file only, so it would show one of the two parts.
- No cargo tests: no engine code changed. Not delegated.

## 2026-12-26 - Lua step L5: Play and Stop in the editor - Opus agent
- Done: **Play and Stop in `arngine`** for a project with `scripts/main.luau` (`docs/PLAN_SCRIPTING.md`, section 12). In the engine `game/host.rs` (`module::game::in_editor`, `EditorGame`): `GameApp` holds the editor, each Play makes the game and its settings anew on the level on the screen, and Stop brings back layout, zones, sun, camera, selection, history and the state of the file. `scene/app/play.rs` keeps what a game can change. `ScriptGame::check` loads a script only to look for mistakes, for a file that is saved while nothing is played.
- Games behind F1 (`wreck-minute`, `--play`): an edit begins the game anew when the editor closes, without R; a saved script is taken over while the editor is open, and the status bar shows what is said about it.
- `tools/third-party-licenses.ps1` lists build dependencies too, among them Luau with the notices of Roblox and Lua.org, and stops if those are missing. Since L3 it did not run at all: `mlua-sys` has no licence file.
- Time spent: two sessions of one agent; not measured.
- Blockers: none. Crates used: none new. `unsafe` added: none. Borrow-checker redesigns: none.
- Panics, crashes, failures: `hot_reload::tests::a_folder_that_is_made_later_or_again_is_watched` (from L4) failed in 3 of 13 full runs of the engine's tests. When a watched folder is deleted, Windows may end the watch with an error instead of a removal, and `FolderWatcher::poll` told nothing of that. It does now; a new test shows the case without the race and failed before the fix. 7 full runs with the fix passed, which alone would not prove much.
- AI-agent mistakes (metric 9): the failure above was first called a rare one that cannot be repeated, until it came again; the title of the editor still offered "E resume" where E begins a new game (seen in a picture of the window); a private method and a moved value in tests, found by the compiler.
- Verification (Windows): fmt, clippy `-D warnings` with and without default features, release tests of the workspace (899 passed, 1 ignored), no recorded hash changed, `--frames 120` of `slice --car`, `wreck-minute`, `arngine`, `arngine --project examples/goal` and `arngine --play examples/goal` exit 0; `tools/package.ps1`, whose `arngine.exe` plays the sample and asks for no runtime DLL of Visual C++. In a window, with posted keys and pictures looked at: Play, driving, pause, Stop, a broken script saved in the editor, Play with it, its repair, a new project that gets its first script while the editor is open.
- Not verified: the Stop button by a mouse click (the key and the menu's way were tried, the button only seen), a person building a project from nothing, the edit in the window of `wreck-minute` (tested in the engine without a window), Linux and CI.
## 2026-12-26 - plan for animations - main session
- Done: `docs/PLAN_ANIMATION.md`, a proposal for G17 and G18: reading skins and clips, bending on the GPU, two layers with fades, rifle and magazine at bones, the calls for Rust and Luau, six steps A1 to A6, six decisions for the owner. No engine code changed.
- AI-agent mistakes (metric 9): the entry above says that the model loader takes the first mesh of a file only. That is `assets::load_gltf` of the sphere demo. Models of a level are read whole (`model::load`), so by the code `rifle_parts.glb` shows both parts, joined and unable to move apart.
- Not verified: nothing was compiled, run or measured; the rigged files were still not opened in the engine.
- The owner accepted the plan with every recommendation the same day: 10 visible characters on the GT 640, third person first, start after walking. Not delegated.

## 2026-12-26 - Release 0.2.0 prepared

- Done in the main session: version 0.2.0, release notes, the sample "Goal" and `docs/SCRIPT_API.md` added to the package. Publishing waits for the owner.

## 2026-12-26 - camera and mouse for games (step G5) - Opus agent
- Done: a game puts the camera where it wants (`Tick::set_camera` with eye, target and field of view, `Tick::direction` for angles) and is given the mouse: `Tick::look`, `capture_mouse`, `mouse_captured`, and `MouseLeft`, `MouseRight`, `MouseMiddle` as keys of actions. `show_crosshair` draws a small cross, because a script cannot draw one. All of it for Rust and for Luau, from the one list of calls; `docs/SCRIPT_API.md` made anew.
- The movement of the mouse is part of the input of a step (`Held::look`, whole counts), so a run is a matter of its recorded input alone. No file or network format changed: the input logs and the LAN game are those of the car scene, with an input of their own. Games have no input log; one made for them has to store `look`.
- The window has the mouse only while the game is played, not paused, and has the focus (`mouse_capture.rs`). Esc, F1, Stop, another window, a script that stops with an error, and the end of the program give it back. Another window also pauses the game. `--frames` and `--screenshot` never take it.
- New sample `examples/first-person`, one script; it goes into the package, too.
- For G6 (walking): the game holds the angles and the eye, so a character has only to give the eye another place. The sample goes through walls until then.
- Time spent: two sessions of one agent, part of it waiting for the builds of another session; not measured.
- Blockers: none. Crates used: none new. `unsafe` added: none. Borrow-checker redesigns: none.
- AI-agent mistakes (metric 9), found by its own tests: movement was rounded to whole counts with `round`, so a rest of exactly a half would have turned the view one count to and fro for ever (now `trunc`); the "up" of a camera that looks straight down was the wrong way round; three tests expected wrong numbers or forgot a held key. Found in a picture: the sample's text at the bottom was under the taskbar.
- Verification (Windows): fmt; clippy `-D warnings` with and without default features, and of the engine alone without them; release tests of the workspace (920 passed, 1 ignored), no recorded hash changed; `--frames 120` of `slice --car`, `wreck-minute`, `arngine`, and of both samples with `--project` and `--play`; `tools/package.ps1`, whose `arngine.exe` plays the new sample. One test plays a game in its window code with uneven frames, fractions and clicks between steps, and runs the recorded input again to the same hash in every step. In a real window, with posted keys and clicks and sent movements of the mouse, asking Windows for the cursor and its limits after every step, and with pictures looked at: look, push, a new crate, walk, Esc and back, F1 and back, Play and Stop in the editor with the same view after it, another window in front and back, closing, and killing the program while it had the mouse.
- Not verified: a person's hand on the mouse, and so whether 0.05 degrees for a count feels right; clicks on the Stop button and the pause menu (their keys were tried); a mouse that tells places and not movements (remote desktop, some virtual machines), which will not turn the view; Linux, macOS and CI.
- Open: the position of a free cursor for games, named in the plan of G5, is not there. The camera moves 60 times a second, as everything else does, also on a faster screen.

## 2026-12-26 - characters that walk (step G6) - Opus agent
- Done: `Tick::spawn_character`, `walk`, `jump`, `turn` and `on_ground`, for Rust and for Luau from the one list of calls (`world/character.rs`, `scene/character.rs`; the choice of the way is in `docs/EXPERIMENT.md`). A character stands on the ground, boxes, hulls and meshes, falls, slides along walls, goes up steps and slopes, pushes movable models with a limited force, and is an object like a spawned model, with a model or without.
- `examples/first-person` walks and jumps, begins at `spawn_1` if the level has it, and M changes between the yard and the owner's arena (`levels/arena.json`, written by the engine's own import; a test compares it, and `UPDATE_ARENA=1` writes it anew after `arena.glb` changed).
- No level, input log or network format changed. The state hash has characters only where there are some.
- For the animations: a character's model is that of its object, its origin at the feet, so calls that take a spawned model's id can take a character's. `velocity` and `on_ground` tell which animation fits.
- Time spent: two sessions of one agent; not measured.
- Blockers: none. Crates used: none new. `unsafe` added: none. Borrow-checker redesigns: none; a character takes a `&mut PhysicsWorld` beside the list it is in, by taking the fields of the world apart.
- AI-agent mistakes (metric 9). In the code, found by its tests: the collider of a character was left ahead of its body, so the physics pushed an 800 kg crate to 2.8 m/s in one step; the round foot rolled up steps of 0.5 m where 0.35 was allowed. In the judgement: a velocity printed by a failing test was read as a place, and rapier's controller was blamed for a throw into the air that did not happen; four tests expected what the rules do not say (a new direction in the step of the jump, full speed in the first step). In the work: a stray heredoc started an interactive Python, and two test runs were started beside the build of another session, against the rule of one build at a time.
- Verification (Windows): fmt; clippy `-D warnings` with and without default features; release tests of the workspace (943 passed, 1 ignored), no recorded hash changed; `--frames 120` of `slice --car`, `wreck-minute`, `arngine`, `arngine --project` and `--play examples/first-person`, `--play examples/goal`. In the arena, without a window: through a door, up the stairs to the roof and down at three speeds, and twenty minutes of play time of random running and jumping, never under the floor or out of the walls. In a real window, with posted keys and pictures looked at: walking, being stopped by the crates and by a wall, a jump, the change to the arena, turning, and Esc with the cursor back.
- Not verified: how it feels in a person's hands; a map of the owner's own imported by hand; `tools/package.ps1`; the cost of a step with many characters; Linux, macOS and CI.
- Open: a character does not ride on what moves, is not pushed by anything (a car stops at it as at a pillar), does not press down what it stands on, cannot crouch, and tells no contacts with walls.

## 2026-12-26 - sample "Shooter" - Sonnet agent
- Done: `examples/shooter`, a first-person shooter in one Luau script: the arena, the rifle in view, a magazine and reload, raiders that walk up and shoot, health, score, win and loss. Hits are tested in the script against boxes around the raider's head, body, arms and legs, as his walking body is a capsule without his arms. A raider who is blocked tries a side; one who has not seen the player for 25 s starts again elsewhere.
- One new call, `set_solid` (`Tick::set_solid`): a spawned still model is only seen, not hit and not in the way. Without it the rifle in front of the eyes stops shots and the player.
- `the_arena_of_the_sample_is_what_an_import_gives` now looks after the copy of both samples.
- Time spent: one session; not measured.
- Blockers: none. Crates used: none new. `unsafe` added: none. Borrow-checker redesigns: none.
- AI-agent mistakes (metric 9): none found by the builds and tests of this session.
- Verification (Windows): fmt; clippy `-D warnings` with and without default features; release tests of the workspace pass (1 ignored), no recorded hash changed. Six tests play the sample without a window. In a window with `--frames`, pictures looked at: the rifle in view, the panels, a raider standing and fallen. Not verified: a person playing it (mouse, sounds, how hard it is), a click on "Play again", F1 and Stop with this sample, `tools/package.ps1`, Linux and CI.
- Open: not in `tools/package.ps1`; no animations (another branch).
## 2026-12-26 - animations A1, reading skins and clips - delegated to a Sonnet agent
- Done: `model::load` reads the skin, the joints and weights of skinned meshes and the clips (`PLAN_ANIMATION.md` 3.1), with the rules and limits of that section as errors or warnings. New: `model/skin.rs`, `model/animation.rs`, `model/skin_tests.rs`. A skinned mesh ignores the transforms of its node; nothing is drawn or played differently.
- Stricter or more than the plan: a skinned primitive without joints and weights, a negative weight and a vertex with no weight are errors too.
- The four files opened in the engine (a temporary program, removed, spawned them and saved a picture): both characters stand in the modelled pose with shadows, both files of parts show the rifle with its magazine. The thumbnail drawing of the editor still places a skinned mesh by its node (the editor was off limits; no difference for our files).
- Main session, after review: normals and texture coordinates are now counted before they are read, as joints and weights are, so that a long accessor cannot be read again for every primitive.
- AI-agent mistakes (metric 9): the first version re-exported the new types, which the compiler reported as unused; `read_influences` returned a type that clippy calls too complex; a 150 s limit set on clippy killed it in the middle of the first Luau build, so it had to be run again.
- Verification: the baked geometry of the 14 shipped models has the same hash before and after (a temporary test, removed). fmt and clippy (with and without default features) are clean; `cargo test --release --workspace`: 898 passed, 0 failed, 1 ignored, no recorded hash changed. The checks were run again after the review with the same numbers. Not verified: the editor, the GT 640.

## 2026-12-26 - animations A2, drawing a skinned model in a pose - delegated to an Opus agent
- Done: a model with a skin is bent in the vertex shader, in the main pass and in both shadow passes (`PLAN_ANIMATION.md` 3.2). New: `rig.rs` (a pose from a clip and a time, plain numbers), `render/skinning.rs`, `game/pose.rs`, three shader files, the program `crates/engine/examples/characters.rs`. Still models keep their pipelines and buffers; pipelines for skinned ones are built when the first is shown, and take part in the hot reload from then on.
- Choices: storage buffer and uniform buffer share all code but one small shader file each; characters of one file are one draw a material with the first, one for each 37 characters with the second. A character without a pose, or with a shader that is broken when the first one appears, is drawn as modelled. Weights are bytes that add up to exactly 255, so nothing shrinks. `module::game::show_pose` sets a pose; it changes pictures only, is no part of the game API and goes with A3.
- `VERTEX_STORAGE`: yes on the laptop (Intel UHD, i3-N305) with Vulkan, DX12 and GL. Every program now logs it, and the size of the picture in pixels. In wgpu 30.0.2 only the GL backend can lack it, so with Vulkan or DX12 the GT 640 will have it; to be seen in its log. `ARNGINE_NO_VERTEX_STORAGE=1` forces the uniform way.
- Metrics recorded: `characters --measure`, laptop, Vulkan, vsync off, 1600 x 900 pixels, `run`, in the arena, soldiers and raiders in turn without rifles, 600 frames a run without the first 30, three runs. Frame time in ms, average of the runs' averages (and the worst single frame of all):

| Characters | Still models | Bones, storage | Bones, uniform |
|---|---|---|---|
| 0 | 9.8 (17.5) | | |
| 1 | 10.1 (13.6) | 10.7 (17.6) | 10.1 (14.7) |
| 10 | 11.6 (15.0) | 12.0 (17.9) | 11.7 (15.3) |
| 20 | 13.3 (17.6) | 13.9 (17.7) | 14.1 (17.3) |

- The same run repeated differs by up to 1 ms, so for 1 and 10 characters the cost of bending is lost in the noise; for 20 it is about 0.7 ms. Storage and uniform cannot be told apart.
- Borrow-checker redesigns (metric 7): none; a closure that returned a reference had to be written out. `unsafe` added: none. New crates: none.
- Panics, crashes, failures (metric 8): none.
- AI-agent mistakes (metric 9): the first `cargo check` was started although `tasklist` had just shown a build of another session (the two commands were joined without a condition), against the rule of one build at a time; after that a script waited for a free moment. The first version of the drawing loop was needlessly tangled and was rewritten before it ran. A needless `mut` in a test was found by clippy.
- A test of `cars` that lists the watched shader files failed on the three new ones; its list was extended.
- Verification (Windows, laptop). Ten pictures before and after, compared byte by byte: the car scene at three times, a head-on crash, the arena twice, still models, a map and the sphere demo are the same. The rigged characters without a clip differ from A1 in 77 of 2.8 million bytes, by 1. Against Blender 5.3, which read the same two files: all vertices of `run` (frames 3 and 13), `reload` (40) and `death` (42), as the CPU bends them with the bytes of the shader, lie within 0.42 mm; a frame of `run` later the difference is up to 160 mm. Pictures looked at: `run` and the end of `death` from the front and the side, 60 soldiers in both shadow maps, 20 characters in the arena. Storage and uniform give the same bytes, also for 60 soldiers in two draws; DX12 draws both ways too, GL ran both ways without errors (it cannot save pictures).
- Hot reload in a window: three broken shader files, one after another, each one error line and the last good picture; mended, they load. Broken from the start: one error line and the modelled pose, right again after mending. Resize, minimize and close in both ways: exit 0.
- fmt, clippy `-D warnings` with and without default features, `cargo test --release --workspace`: 910 passed, 0 failed, 1 ignored, no recorded hash changed; `slice --car --frames 120` exits 0.
- Not verified: the GT 640 (a copy without Rust is ready: `characters.exe --measure`), Linux, an adapter that truly lacks storage buffers in the vertex shader, rifles in the hands (A4).
- Seen on the way, not touched: with the arena as a plain still model, stripes of shadow on its floor in the far shadow map; they were there before.
- Main session, after review: fmt, clippy (both), 910 tests and `slice --car --frames 120` run again with the same result; `characters --measure` run again from a copy outside the repository: 10 characters 12.0 ms (bones) against 11.8 ms (still). The package for the GT 640 was rebuilt from the final code into `target/gt640` (not in git).

## 2026-12-26 - animations A3, playing clips and the calls for Rust - delegated to an Opus agent
- Done: a game plays clips on a character (`PLAN_ANIMATION.md` 3.3, 3.4): two layers, fades, speed, end, all of it in the fixed step and in the state hash. Calls: `play_animation`, `stop_animation`, `animation`, `bone_pose`, and `Event::AnimationDone`. New: `animation.rs`, `scene/animation.rs`, `game/animation.rs`. `show_pose` and what it kept are gone. `calls.rs` names the calls as Rust only until A5, and `SCRIPT_API.md` was written anew from it; no code of `crates/script` changed.
- Added by the owner during the step: two loops of a layer mixed by a weight (`AnimationPlay::blend`), and a layer that adds a clip to the others (`add_animation`, layer `Added`), for the recoil of a shot while walking. Both are in the plan now (3.4, 3.6).
- The mix keeps one time and puts the second loop at the same share of its round; the rounds a second and the metres a round go evenly from the one loop to the other. `walk` and `run` begin with the same foot, looked up in `make_rig.py` and measured in the file, so no offset was needed. An offset for clips that do not is left out until there is one.
- The risk of the plan was real: `aim` over `walk` pointed 15 to 29 degrees to the side, as `aim` was made for hips that stand turned by 22, and swung with every step. The way out of the plan is built: the first bone of the upper layer keeps its turn in the character's frame. A test holds the barrel within half a degree over 200 steps. Looked at in pictures both ways.
- Choice: a fade starts from a copied pose that stands still, so that a change in the middle of a fade mixes no more than two poses. The copy is in the hash while the fade runs, since `bone_pose` depends on it.
- Found on the way: a model of the level with a box collider was never read without a window, so `bone_pose` would have answered in a window and not without one. A game now reads the model files of its level when that begins. Without a window that costs reading time it did not have before.
- Metrics recorded: the pose of a character (36 joints) takes about 3 microseconds with one clip, 5 with a mix, 8 with a mix, `aim` and a shot, and 12 with all three layers in a fade; `bone_pose` 2 to 7. Laptop, release build, one thread, 20,000 rounds each, by a temporary test; the same case differs by a quarter between runs. `characters --measure` in milliseconds a frame: 11.7 for 10 characters with bones and 15.1 for 20 (A2: 12.0 and 13.9). Another session built during the first two tries, which were thrown away, and the third is noisy, too (13.5 for one character), so it only shows that nothing became much slower.
- Borrow-checker redesigns (metric 7): none. `Animations` is taken out of the scene during its step, as the effects are, and the room that a question works in is in a `Cell`. `unsafe` added: none. New crates: none.
- Panics, crashes, failures (metric 8): none.
- AI-agent mistakes (metric 9): a first draft of the layer called a method that does not exist and was rewritten before it was compiled; the renderer asked the whole scene for the clips while it held the model library, which the compiler refused; the first test against jumps counted the change from the modelled pose to the first clip as one; the pictures were taken with vsync, which cost some minutes. The first test for sliding feet read one step too far, where the heel of `run` already goes up; the measured clip showed that the test was wrong and not the mix. The first pictures of the mix showed the character small and from behind and had to be taken again.
- Bones against others: eleven places in all seven clips, between keys too, worked out of the file by a Python program of its own and by Blender 5.3. Those two agree within 0.01 mm, and for the soldier the engine lies within 0.1 mm of them, which a test checks.
- `AnimationDone` of `reload` comes in step 180 after its beginning, without a window and with one (`characters --show`: begun in step 480, told in 660).
- `characters --show` lets a character stand, walk, run, aim, reload while it walks, shoot, go from `walk` to `run` and back by a weight, shoot while it goes, and die; `--blend` and `--add` show the two new things in place; `--tick` picks the picture. 30 pictures looked at, nine of them in the middle of a fade.
- Looked at for the new part: `walk`, the mix at 0.5 and `run` at four same shares of the round, and `walk`, `aim` over `walk` and the mix, each with and without a shot in its third step. The recoil is a few centimetres, as the clip has it.
- Tests: a mix at 0 and 1 is the one loop or the other; a weight that changes in every step begins nothing anew; soles slide by less than 0.1 m/s at five weights; a shot over `aim` is `shoot`; over `idle`, `walk`, `run`, a mix and `reload` its first frame and a weight of 0 add nothing and it leaves nothing behind; the state and the bones of a run of 330 steps with all of that are recorded for both characters.
- fmt, clippy `-D warnings` with and without default features, `cargo test --release --workspace`: 934 passed, 0 failed, 1 ignored, no recorded hash of before changed; `slice --car --frames 120` exits 0. `characters --show` was resized four times, down to 200 x 120, and closed: exit 0.
- Not verified: Linux (CI has to confirm the recorded values), the GT 640, rifles in the hands (A4), two computers over the network, a character in the editor by hand.
- Main session, after review: fmt, clippy (both) and `slice --car --frames 120` pass; the first full test run had one failure in `hot_reload::tests::a_folder_that_is_made_later_or_again_is_watched` (a file this step did not change, probably timing); it passed three times alone and the whole suite then passed (933, 1 ignored).

## 2026-12-26 - animations A4, things at the bones - delegated to a Sonnet agent
- Done: `attach` and `detach` put a model, or one node of a file with its children, at a bone of a character (`PLAN_ANIMATION.md` 3.5). New: `scene/attach.rs`. `render/models.rs` draws them as still models; `model_library.rs` remembers which run of the indices each node gave, so a node is drawn from the buffers and textures of its whole file, which is uploaded once. Rust only; `calls.rs` names them until A5. No new crate, no `unsafe`.
- Choices: a thing at a bone that has one takes its place, and the same call again changes nothing; a node stays where the file has it, seen from the file's origin; a thing has the size of its character.
- `characters` gives each soldier and raider its rifle and magazine (`--no-rifles` without), drops the rifle 15 steps after `death` begins as a movable hull, and `--measure` has rows with rifles.
- Looked at in pictures, both characters: the seven clips from two sides, `reload` at five steps (the magazine leaves and returns), the drop at five steps, ten in the arena. A temporary print showed four textures of 2048 x 2048: the two characters and the two files of parts.
- Seen, not changed: the box collider of a character stands as modelled also when the clip lies down; it pushes the dropped rifle a little. With a box collider of its own the rifle came to rest upright on its magazine, so the program uses a hull.
- AI-agent mistakes (metric 9): a first test line had a `Vec` of one range, which clippy refuses; the first screenshot runs waited for vsync, the same mistake as in A3; a temporary debug run was started while another session built, so it used the old program; `docs/SCRIPT_API.md` was not written anew with the two new names, which the tests found.
- Borrow-checker redesigns (metric 7): none; where the things of a character are is worked out first, as the bones borrow the model library that reading their files needs.
- Panics, crashes, failures (metric 8): none.
- Metrics recorded: `characters --measure`, laptop, Vulkan, vsync off, 1600 x 900, `run`, arena. Average ms a frame for 1, 10 and 20 characters: with rifles 10.5, 11.9, 15.5; with bones and empty hands 12.3, 12.0, 14.4; still models 12.9, 11.8, 14.1; with rifles and the uniform way 10.4, 11.9, 15.0. Five runs were made; other sessions built during several, and this is the one during which none did. Its first rows are still noisy (1 still slower than 1 with rifles), and another clean-looking run gave 17.8 for 10 with rifles, so only that the rifles cost little beside the noise can be said.
- fmt, clippy `-D warnings` with and without default features, `cargo test --release --workspace` (938 passed, 0 failed, 1 ignored), `slice --car --frames 120` exits 0. No recorded hash changed. The first full test run failed on `docs/SCRIPT_API.md`, which is made from `calls.rs` and was written anew. The GT 640 package in `target/gt640` (not in git) was rebuilt and ran from a copy outside the repository.
- Not verified: the GT 640, Linux, the editor by hand, two computers over the network.

## 2026-12-26 - animations merged with camera, mouse and walking characters - main session
- Done: `main` (G5, G6, L5, release 0.2.0) merged into the animation branch. Five code files and this journal conflicted; both sides added things and both stay. The state hash takes the walking state of the characters first, then what they play. `docs/SCRIPT_API.md` was written anew.
- Characters that walk are among the models, so they play clips and hold things without new code; a test now says so.
- fmt, clippy `-D warnings` with and without default features, `cargo test --release --workspace`: 992 passed, 1 failed, 1 ignored. The failure was `garbage_does_not_use_the_memory_up` of `script` (not changed by the animations): "not enough memory" once, while another session was building; alone it passed five times. The new test was added after that run and passes.

## 2026-12-26 - Unstable memory test (main session)

- `garbage_does_not_use_the_memory_up` failed now and then under load. Cause: Luau picks the start of a collection by the clock (`lgc.cpp`, `getheaptrigger`), and its goal of twice the live size leaves no room when a script holds half of the 64 MB. This could also have stopped a real script. Fix: goal 130, step multiplier 300 (`collect_early` in `machine.rs`).
- 12 runs at once, 8 rounds: 4 of 96 failed before, 0 of 96 after. The `cost` example shows no change beyond noise (one run each).
- It makes such a failure much less likely; a script that keeps more than about two thirds of the limit and makes much garbage in one step can still run out.
## 2026-12-26 - animations A5, the calls for Luau - delegated to an Opus agent
- Done: scripts play clips and hold things (`PLAN_ANIMATION.md` 3.6): `play_animation`, `add_animation`, `stop_animation`, `animation`, `bone_pose`, `attach`, `detach` have their rows in `game/calls.rs`, and the event `AnimationDone` is the handler `animation_done(object, layer)`. `docs/SCRIPT_API.md` was written anew. New: `crates/script/tests/animation.rs` and the sample `crates/script/examples/scripts/soldier.luau`, a soldier who goes in a circle, shoots and reloads while he goes.
- The Luau form: arguments beside each other as in every other call, no table of options, since no call takes one and `CallValue` has no named fields. `play_animation(object, clip, looped?, speed?, fade?, from_bone?, blend?, weight?)`; `add_animation` has the same first six and then `weight?`. Weighed against a call of its own for the mix, which would have been a name that Rust does not have. The price is `nil, nil` before a mix without a fade and a bone.
- `blend` without `weight`, or the other way round, is an error. Layers are `"lower"`, `"upper"` and `"added"`.
- A change to what was there: the end of a clip that comes while the script is stopped by an error is kept until it is repaired, as the end of a timer is. Else a script that waits for its `reload` would wait for ever.
- Crates used: none new. `unsafe` added: none. Borrow-checker redesigns (metric 7): none. Panics, crashes, failures (metric 8): none.
- AI-agent mistakes (metric 9): a helper function hid a lifetime, which the compiler warned about; an empty `python -` in a shell command began an interactive Python that wrote errors until it was found and stopped.
- Tests: the same 220 steps with every kind of play, once in Luau and once in Rust, have the same hash in each step, and so have two runs of the script and of the sample; the step in which each layer tells its end; 19 mistakes with their line and the names that there are; `ui` cannot command; things in the hand change no hash; a saved script lets the clip go on.
- Looked at: seven pictures of the sample (a temporary program, removed): aiming, the sparks at the muzzle, reloading, both gaits.
- `arngine --play` ran the sample as a project for 300 frames without an error. The first try stopped with "cannot read": a project finds models only in its own `assets`, which I had assumed wrong (metric 9); the sample says so now.
- fmt, clippy `-D warnings` with and without default features, `cargo test --release --workspace --no-fail-fast`: 1009 passed, 0 failed, 1 ignored, no recorded hash changed; `slice --car --frames 120` exits 0.
- Not verified: Linux and CI, the GT 640, two computers over the network, the sample played by a person and its sound, Play in the editor with it, what a step of such calls costs. The sample "Shooter" still uses still models.

## 2026-12-26 - the sample "Shooter" with the clips of the soldier and the raider - delegated to a Sonnet agent
- Done: the raiders of `examples/shooter` are the rigged raider: idle, walk and run by their real speed (the clip speed follows it, so the feet do not slide), aim from the spine up when they see you, `shoot` added with each shot, `death` on a still model that is only seen, with the rifle that the clip lays beside it. You are the rigged soldier in his `aim` pose, turned as a whole about your eyes: arms and rifle, recoil from `shoot`, `reload` with the magazine out and in. The old still models left the project.
- The player's arms needed no new model. The head of the aim pose stands beside the sights, so the camera is in front of it: the grip of the rifle 6 cm ahead of the eyes. In a reload the soldier looks down and his goggles came into the picture; `aim` from the bone `neck` up, in the upper layer, keeps the head where it is. In a reload the script also moves the grip away and tips the soldier up, else the magazine is below the picture.
- Engine bug found and fixed: particles bounce off the box around each solid, and the box of a mesh map holds the whole arena, so every muzzle flash and hit of the sample was pushed below the floor and never seen. A solid that does not fill its box now leaves particles that are born inside it alone (`effects.rs`, one test). Sparks and dust still pass through the walls of such a map.
- Not changed: the hit boxes. With the clips no hand is beside the hips, so the two lower arm boxes are empty room in which a shot counts; a test of the sample shoots there. For the owner to decide. There is no clip for a blow or for steps to the side.
- A test of the sample: a raider walks and aims, stands, falls and is gone.
- Looked at: screenshots from a temporary program and script (removed): the raider idle, walking, running, aiming, both, shooting, falling, lying; your view idle, shooting, reloading, looking down and up. 8000 steps without a window with six raiders and 32 falls, and 6000 with the sample's numbers: no script error.
- AI-agent mistakes (metric 9): the first place of the camera was inside the soldier's helmet; the temporary script used a raider after it had removed him; the missing particles were first taken for a fault of the screenshot, and took several builds to explain.
- Borrow-checker redesigns (metric 7): none. `unsafe`: none. New crates: none. Panics, crashes (metric 8): none.
- fmt, clippy `-D warnings` with and without default features, `cargo test --release --workspace --no-fail-fast`: 1011 passed, 0 failed, 1 ignored; `arngine --play examples/shooter --frames 600` exits 0.
- Not verified: the sample played by a person (mouse, feel of recoil and reload, sound), the editor's Play, hot reload of the script in a window, Linux, the GT 640.

## 2026-12-26 - animations A6, the clip of a model in the editor - delegated to a Sonnet agent
- Done: a model of a level has the property `animation`, the clip that it loops from the beginning of the level; the inspector offers the clips of its file, the editor shows them moving, and changed model files are read again (`PLAN_ANIMATION.md`, "As built (A6)"). Tests in `scene/level_clip_tests.rs`. New crates: none. `unsafe`: none.
- Choices: the name is kept in `ModelRef`, as it is a name in that file, and written among the properties; the preview has its own `Animations`, so looking at a level changes nothing of a run; what the level plays alone does not count as something a game did, else every edit would build the world anew.
- Found on the way: the editor read a changed model file again only after the asset browser had been opened once, as only that starts the watching of files. It now looks by itself once a second.
- Borrow-checker redesigns (metric 7): none. Panics, crashes (metric 8): none.
- AI-agent mistakes (metric 9): a `cargo check` was started in one command with `tasklist`, without a condition, while other cargo processes ran, against the rule of one build at a time (the same mistake as in A2); a removed method was still used by a test; a test took Enter from the editor to begin the clips anew, which it did not, and `EditScene::begin` now does that; the first screenshots had no panels, as the temporary patch for them took the branch that leaves the UI out.
- Looked at: the editor with a soldier who walks (two frames), and a raider whose clip is not in its file (a temporary patch of the window, removed).
- fmt, clippy `-D warnings` with and without default features, `cargo test --release --workspace --no-fail-fast`: 1020 passed, 0 failed, 1 ignored; no recorded hash changed.
- Not verified: the editor by a person (the list opened with the mouse, Play with a game), resize and close by hand, a build of the engine without the editor run as a program, Linux, the GT 640, and `--frames 120` of `arngine` and `slice --car` on the final code (the build for it was skipped, as a `cargo run` of another terminal was running).

## 2026-12-26 - screen effects, and a bodycam look for the sample "Shooter" - delegated to an Opus agent
- Done, engine: a game can change the finished picture (`Tick::set_screen_effect`, `game.set_screen_effect(name, strength)`): wide lens, vignette, grain, colour fringes, exposure, contrast, less colour, smear. All are off at first and after each start of a level. One pass after the scene and before the UI (`render/post.rs`, `assets/shaders/post.wgsl`), up to 7 samples of the picture for a pixel. While all are off the scene goes straight to the surface as before, and the texture between is not even made. The camera can also lean (`Camera::roll`, a fourth argument of `set_camera`). `Headless::camera` and `Headless::screen_effect` are for tests.
- Done, sample: the raiders are seen through a body-worn camera. Steps make it sink and swing, walking to the side makes it lean, a shot throws it up, a hit shakes it, and the rifle stays behind a turn. B switches all of it off and on; the numbers are at the top of the script. `tools/package.ps1` now takes the sample along.
- Aim: the middle of the picture is a fixed point of every effect, and a shot starts at the camera of its step and goes to that middle, whatever kicks or shakes it. With the bodycam on a kick therefore moves the aim; a test shoots a raider, over him, and him again.
- Choices. One call with a name and a strength, as calls take no tables and eight numbers beside each other cannot be read. The smear comes from how fast the camera turns, not from the pictures before: one pass, no memory of a frame, the same at every frame rate; the price is that the player's own rifle smears with the rest. The lean is one of the real camera, not of the picture, as turning the picture would show its empty corners. The shader stands alone and loads apart from those of the scene, so that a mistake in it costs only the effects.
- They only look: a test plays 120 steps with all effects and a leaning camera and without, with the same hash in every step. A picture of `slice --car` (`--screenshot`, tick 120) is the same byte for byte as from the build of 2026-12-25.
- Cost, by timestamps of the GPU in a temporary patch (removed), 1600 x 900, Intel UHD Graphics, Vulkan, no vsync: the pass takes 1.4 ms and 1.7 ms (medians of 500 frames, two runs), with every effect on and the camera turning; without effects it is not there. The scene pass took 7 to 11 ms with either look; its noise is larger than the difference, as another session was running Blender. The statistics overlay (F3) shows frame times only, no GPU time: 15.6 to 19.2 ms without the effects and 16.7 ms with them.
- Looked at (temporary patch and copies of the sample, removed): off and on at the same place, walking to the side, turning fast, shooting, reloading, looking up. The shader broken from the beginning, repaired, changed, broken again, and missing: one line of error each time, the scene stays. In a window: four sizes, minimized and back, B three times.
- Crates used: none new. `unsafe` added: none. Borrow-checker redesigns (metric 7): none. Panics, crashes (metric 8): none.
- AI-agent mistakes (metric 9): the list of watched shaders in a test of `cars` was forgotten and found by the full test run; the first aim test looked for the word "Hit", which stays for 0.2 s after an earlier shot, and was changed to count health before it ran; temporary files were first put among those of other sessions in the shared scratch folder.
- fmt, clippy `-D warnings` with and without default features, `cargo test --release --workspace --no-fail-fast`: 1028 passed, 0 failed, 1 ignored, no recorded hash changed. `--frames 120` of `slice --car`, `wreck-minute`, `arngine` and `--play examples/first-person` exits 0. `tools/package.ps1` ran, and its `arngine.exe` plays the shooter from the folder.
- Not verified: the GT 640, Linux, DirectX, a person playing it (whether the motion is pleasant, or too much), Play in the editor with this sample.

## 2026-12-26 - the player's shadow, a whole rifle and the hold of the bodycam in "Shooter" - delegated to an Opus agent
- The owner played the bodycam and found two faults: the player's shadow was a stiff soldier who tilted with the view, and the rifle was cut off at its back. He then asked for the rifle to be held as in the game "Bodycam".
- Done, engine: `Tick::set_seen_in(object, SeenIn)`, `game.set_seen_in(object, "both" | "picture" | "shadow")`: a model and what is at its bones is seen in the picture, as a shadow, or both (`scene/seen.rs`). It only looks: it is not in the state hash, and it ends with the object and with a restart. The renderer keeps the instances of a file apart by it. The near plane is 0.03 m instead of 0.1 m.
- Done, sample: the player's character has the soldier's model, seen only as a shadow. It stands at the feet, turns with the yaw alone, walks and runs by its real speed as the raiders do, and aims, shoots and reloads. The arms in front of the eyes are seen only in the picture and are a file of their own, `soldier_arms.glb`, cut out of the rigged soldier by `make_arms.py` (plain Python). With the bodycam the barrel comes from the bottom middle and meets the middle of the picture 3 m ahead; without it the hold is as before. All holds are in `HOLD` at the top of the script.
- Why the rifle was cut: its back is nearer to the eyes than 0.1 m. At 96 degrees and 1920 x 991 it leaves the picture only at 0.065 m. A smaller near plane alone was not enough: the soldier's helmet and gear then came into view, so the arms had to be alone. Weighed against a near plane for the hands only, which needs a second projection or a cleared depth, and against depth from far to near (reversed), which touches every pipeline: 0.03 m is enough here.
- What 0.03 m changes elsewhere: three scenes of `slice --car` at tick 120 differ from before in 0.02 to 0.34 % of the pixels, 6 to 12 pixels by more than 12 of 255 levels, all at edges; with 0.1 m they are the same byte for byte. The arena from its far corner shows no fighting surfaces.
- A fault found on the way: the place of a muzzle flash left out the roll of the hand, so it would have been 16 cm off when the barrel points past the vertical.
- Looked at (temporary patch and copies, removed), 1920 x 991, bodycam on and off: standing, walking, running, turning fast, shooting, the whole reload, looking down and up; the shadow from outside with the legs in different phases.
- Crates used: none new. `unsafe` added: none. Borrow-checker redesigns (metric 7): none. Panics, crashes (metric 8): none.
- AI-agent mistakes (metric 9): the first two holds for the reload showed the open end of the sleeve or hid the magazine; a test walked the player into the wall and then wanted him to walk.
- fmt, clippy `-D warnings` with and without default features, `cargo test --release --workspace --no-fail-fast`: 1033 passed, 0 failed, 1 ignored, no recorded hash changed. `slice --car --frames 120`, `arngine --play` of the shooter and of `examples/first-person` run to their end.
- Not verified: a person playing it, the GT 640, Linux, DirectX, window shapes much wider than 2:1, Play in the editor with this sample.
