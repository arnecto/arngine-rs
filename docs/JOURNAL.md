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

### 2026-12-21 - front panels and edge lists (step D1, relaxation left out) - done by Claude Duet
- Done: step D1 of `docs/PLAN_PANEL_CAGE.md` without its relaxation, as the owner chose after the first result. `Faces.panels` gives every face a panel (`panels.rs`): the parts and the front fenders by their node (the fenders were mapped to no part and stay so, but now have a panel tag), the `Body` node by bands of x and height from `make_sedan.py` (front end, rear end, roof, floor, body sides); `crease::cut` copies the tag like `parts`. `car_type.rs` is not on `main`, so the sedan's bands are in `panels.rs`; the generated body gets coarse panels. `sheet.rs` (`SheetTopology`) lists the edges of the front panels' paint triangles (not between two panels, not touching glass or lamps). New tests: `front_sheet_keeps_its_edge_lengths` (no worse than before D1), `the_physics_digest_stays_as_recorded` (pose, velocities, wheels, hull points, parts, drive damage, bend of four scenes), panel checks on the model and the generated body, edge-list rules on a flat sheet. Spec 3.12 item "Front panels".
- Edge stretch before D1 (edges inside a front panel, length / undamaged length - 1, 50 km/h, as drawn, Linux): thin pillar max 483.18 %, 99th percentile 281.93 %, shortening max 78 %; offset barrier 262.36 % and 177.64 %, shortening 74 %. Target for D2: max 5 %, 99th percentile 2 %.
- Tried and left out: a stretch-only relaxation of the drawn front sheet after the imprint, as the plan described (10 Jacobi sweeps averaged per point, region = points moved over 0.5 mm plus two rings outside the core, pinned within 5 mm of the obstacle and where another panel keeps the point, a second imprint). It was a drawing-only layer (the dented body, parts and physics untouched; the physics digest was identical with and without it in four scenes at every tick). Result: 99th percentile 282 -> 199 % (thin) and 178 -> 77 % (offset), but max 483 -> 1,120 % and 262 -> 537 %; 100 and 1,000 sweeps gave about the same, also with the pins loosened. Cause: the dents and the imprint place the points that must stay (at the obstacle, on borders kept by a higher panel, at the region's edge) further apart than the sheet between them is long, so no local relaxation can remove the stretch; the second imprint adds single long edges. Even on a free flat sheet averaged Jacobi needs about 1,000 sweeps to bring 96 % down to 2 %. The code is kept outside the repository (project folder `arngine-rs-sheet-d1/wip`).
- Plan estimate error (not an implementation mistake): the plan expected D1 to remove the stretch, from the 14 cm noted under "Obstacle imprint"; the real stretch is 3 to 5 times that, and its limits need panels that move as a whole (D2).
- Time spent: about 50 minutes wall clock (reading about 10, panels and edges 10, relaxation and measurements 10, waiting for the owner's choice 5, cleanup, checks, screenshots and docs 15). Not delegated: done in this thread.
- Crates used: none new. Borrow-checker redesigns: none (one local fix in the relaxation: a second `Arc` handle so the sweeps could borrow `self`). `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first runs of both tests disabled the relaxation before `SceneData::start`, which rebuilds the car, so "before" and "after" were the same run (caught because nothing changed).
- Verification (Linux, lavapipe for screenshots): fmt, clippy `--all-targets -D warnings`, 251 release tests pass (240 engine, 11 binary); car `6badf3cf6249af1c` (twice, and with `scenes/default.json`), sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, unchanged and equal to Windows; the recorded physics digests also pass on plain `main`. Screenshots of both test scenes with the old and new executable match (2 pixels differ in one, debris timing). Window smoke test on Linux (Xvfb): resize to 500 x 400 and 1200 x 700, minimize and restore, R, Esc closes, no panic. Not verified: Windows run of the new tests (the recorded digests assume Windows matches Linux, as the car hash does), frame time (no change expected: nothing new runs per frame or per step), hot reload and the editor by hand (untouched code).

### 2026-12-21 - two-car base for the panel steps (step D-1) - done by Claude Duet
- Done: `feature/sheet-base` = `feature/sheet-d1` (D1 on `main`) merged with `feature/car-crossover` (car type registry, crossover model, data file and hulls). The only text conflict was this journal (both sides kept, in date order). The panel bands moved from `panels.rs` into the registry: `panels::Bands` (level lines 1, 5, 6, rail half width, key columns, and whether the rear end stops at the window base) with `Bands::body`, and `CarType::panels()` gives the sedan's (unchanged values) or the crossover's (from `make_crossover.py`: long roof to the tailgate's lip, upright tailgate, so the body above the window base behind the rear posts belongs to the sides). `car_model::load` takes the car type. Tests: crossover band points, and every face has a panel for both models (counts printed). Spec 3.12 "Two cars for the panels".
- Time spent: about 40 minutes wall clock, including a hold while the owner checked that GitHub was up to date (it was; nothing changed). Not delegated.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: a Python edit left one closing brace too many at the end of `car_model.rs` (caught by `cargo fmt`); the first window smoke script sent keys with `xdotool key --window`, which winit ignores (fixed by focusing the window and sending plain keys).
- Verification (Linux, Xvfb + lavapipe): fmt, clippy `--all-targets -D warnings`, 269 release tests pass (257 engine, 12 binary). Hashes at 1,000 ticks: sedan `--car` `6badf3cf6249af1c` (also `--car-type sedan` and `--scene scenes/default.json`), sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, scenes thin-front `cc663bd44eb00042` and offset-front `f9f6e2a305f6a5d6`, the four physics digests: all unchanged. Crossover `--car --car-type crossover`: `a9d93ff3589b1ec6` twice; plain `feature/car-crossover` (2cdbd7f) gives the same on Linux, so it is a Linux/Windows difference (Windows `f6fd29d03a5f4fdc`), not the merge. Window with both types: resize to 500 x 400 and 1200 x 700, minimize and restore, R, E (editor shows `crossover 1` and `Loaded cars/crossover.json`), hot reload of the running type's data file (reloaded twice), Esc closes with exit 0.
- Not verified: Windows (the crossover hash there should stay `f6fd29d03a5f4fdc`).

### 2026-12-21 - deformation pipeline in its own module (step D0) - done by Claude Duet
- Done: step D0 of `docs/PLAN_PANEL_CAGE.md`. New `deform.rs` with `Deform`: the undamaged and dented points, the hood's buckle, the fold lines, the hood height, the drawn bend (`lattice`), the drawn points (`shown`) and the hulls' bend (`hull_bend`); `Deform::new` (hood points, from the surface after the folds are cut), `dent_body` (crumple, imprint, followers, folds, hood buckle: the body part of the old `CarSim::apply`) and `show` (the lattice bend). `CarSim` holds one `deform` field; its `apply` calls `dent_body`, pushes the collision hulls as before, then `show`. The rest of `car.rs` reaches the moved fields through `self.deform` (same order of operations, no behaviour change). The plan estimated 400 moved lines; the pipeline itself is about 50 lines, the rest of `car.rs` only changed field paths.
- Time spent: about 15 minutes wall clock. Not delegated.
- Crates used: none new. Borrow-checker redesigns: none (the hulls loop stayed in `CarSim::apply`, so `Deform` needs no access to the collision parts). `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first rewrite dropped the `Lattice` import that `CarSim::lattice()` still needs (compile error, fixed).
- Verification (Linux, Xvfb + lavapipe): fmt, clippy `--all-targets -D warnings`, 269 release tests pass (257 engine, 12 binary, including the recorded physics digests). Hashes at 1,000 ticks unchanged: car `6badf3cf6249af1c`, sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, crossover `a9d93ff3589b1ec6` (Linux), scenes thin-front `cc663bd44eb00042` and offset-front `f9f6e2a305f6a5d6`. Screenshots of both test scenes at 3 s with the base and the D0 executable (a throwaway build that freezes the scene and places the camera, not committed): identical to the pixel. Window, both types: resize, minimize and restore, R, E, hot reload of the car file, Esc closes.

### 2026-12-21 - draw-in of the drawn front sheet (experiment on D0) - done by Claude Duet
- Asked: check the owner's hypothesis that the front sheet stretch comes from the slope of the dent's push along its direction, and try a one-pass tangential draw-in on the visible shape. Branch `feature/sheet-drawin` on `feature/sheet-d0`.
- Hypothesis on the cause: confirmed. For the most stretched edges of the body's points the push along the direction alone gives the measured stretch within 1 to 3 points (thin pillar sedan: 483 % measured, 487 % by the push alone, -24 % by the rest of the move alone) and `sqrt(1 + g^2) - 1` of the slope `g` matches; of the edges stretched over 5 %, 60 to 80 % get at least half of it from the push alone (test `front_sheet_stretch_follows_the_slope_of_the_push`, ignored, prints). The slope has two sources: the smooth falloff beside the obstacle (`WRAP_RADIUS`, `Dent::radius`; with the imprint switched off the maximum is 274 to 305 %, slope up to 4) and a jump right at the obstacle's outline (slope 5 to 22): `ObstacleShape::facing` takes the entry face of a line beside the box from the side faces too, so when a step's direction tilts a few milliradians towards a side, every point beside the box sees the surface level with the box's middle instead of its face. The imprint then gives those points nothing and `crumple` weakens them by `recess`, while the points inside the outline are pressed to the face.
- The remedy as written does not work: a shift across the direction with the push kept on each point (`u(s)` of the material point) cannot shorten an edge below `|g|` times its length across, so the stretch stays at least `|g| - 1` (slope 5.8: 480 % instead of 488 %). Arc length is kept only if the point also takes the push of the place it is drawn to. Implemented that way.
- Done (visible shape only): `Deform` keeps a drawing copy `drawn` (dented by `Dent::crumple_drawn` and `imprint_drawn`, which use `facing` without the side faces the line passes beside), `drawn_in` (per point move, never shrinks) and `visible` (drawn + move + followers + the folds and hood buckle the body's points have). `Dent::draw_in`: one pass for the push on the outline, a 9 x 33 arc-length table on the stack for the analytic profile `smooth(b / radius) * (WRAP_REST + (1 - WRAP_REST) * smooth(b / WRAP_RADIUS))`, one pass that moves each point that was `b0` beside the outline to the place whose arc length is `b0` (towards the obstacle, never past the outline) and pushes it in by the profile's difference; the share of the depth by the point's place between core and front. `show` bends `visible`. `dented`, the body's points (`body()`), hulls, parts, drive damage and the state hash are untouched. Tests: `front_sheet_keeps_its_edge_lengths` now runs both cars and guards the drawn sheet at the new values; `drawing_in_keeps_the_sheet_round_a_pillar_from_stretching` (damage.rs); `the_bend_is_drawn_and_repaired_by_reset` compares with `visible`; ignored timing `drawn_dent_cost`.
- Results (50 km/h, 300 ticks, edges inside front panels, max / 99th percentile, Linux): before (body points) sedan thin 483.18 / 281.93 %, offset 262.36 / 177.64 %; crossover thin 677.54 / 324.11 %, offset 1500.03 / 280.56 %. After (drawn sheet before the whole-body bend) sedan thin 136.42 / 33.48 %, offset 184.04 / 58.62 %; crossover thin 140.58 / 48.95 %, offset 640.63 / 145.41 %. Shortening max 77 to 80 %. Targets (5 % / 2 %) not reached. Each half alone: the `facing` fix alone 352 / 290, 374 / 217, 481 / 305, 571 / 240 %; the draw-in alone 520 / 66, 262 / 69, 644 / 122, 1484 / 170 %. The whole-body bend adds about 30 to 45 points to the 99th percentile on top (as drawn: 148 / 80, 186 / 79, 195 / 86, 635 / 158 %; before 495 / 327, 298 / 210, 727 / 366, 1505 / 314 %).
- What still stretches: the analytic profile is not the push of every point (rows at other heights, the contact falloff in height, `recess`, wrinkles), so short edges near the outline keep slopes of 2 to 3; edges along the direction where the push changes along them (offset barrier, top corner); the corner of a two-dimensional outline (barrier). Look: the nose wraps round the pillar and the fender no longer reaches forward, but an inextensible wrap needs material from the sides: the front corners are drawn in by up to about 25 cm, cross the front wheel, and the lamp and bumper ends look ragged. Wheels, parts that come off and the hulls do not follow the drawn sheet.
- Cost (ignored test `drawn_dent_cost`, 40,720 points, Linux container, release): plain crumple + imprint 0.75 to 0.84 ms; the drawing's crumple + imprint + draw-in 1.6 to 2.2 ms per crushing step, of which draw-in 0.64 to 1.0 ms. Over the +1.5 ms budget here; Windows not measured.
- Hashes and digests: unchanged, since the state hash covers the body's points and not the drawing: car `6badf3cf6249af1c`, crossover `a9d93ff3589b1ec6` (Linux), sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, thin-front `cc663bd44eb00042`, offset-front `f9f6e2a305f6a5d6` (two runs each); the four recorded physics digests pass.
- Time spent: about 2 hours 40 minutes wall clock (measuring 35 min, four draw-in variants 60, builds and screenshots 35, checks and docs 30). Not delegated.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first draw-in kept the push on the material point and accumulated a stored shift (the bound above; p99 141 %, max 477 %); a first version of the drawing's folds called `Creases::fold` a second time, which latches the side creases' strength and would have changed the body's points (caught by reading `side_crease.rs` before running; the drawing now reuses the folds' offsets); an early exit that compared only the shift across with the stored move broke the result (2,147 %), reverted; a profile fitted from the dented points per step was worse than the analytic one (dropped); a Python edit dropped the table's lookup functions and a closing brace (compile error).
- Verification (Linux, Xvfb + lavapipe): fmt, clippy `--all-targets -D warnings`, 270 release tests pass (258 engine, 12 binary). Screenshots at 3 s, D0 vs draw-in, both scenes and both cars, three-quarter and top views (throwaway freeze/camera build, not committed). Window: resize to 500 x 400 and 1200 x 700, minimize and restore, Esc closes. Not verified: Windows (hashes, timing).

### 2026-12-21 - draw-in, round 2: wheels, crossover offset, cost - done by Claude Duet
- Asked (owner, after checking 52db2dd on Windows): keep the drawn-in sheet out of the front wheels and arches and the front corner from going bare; find what holds the crossover's offset hit at 145 %; best numbers and a realistic limit; close-ups; fit +1.5 ms per crushing step. New commits on `feature/sheet-drawin`.
- Wheels and corners: the close-ups showed that what went bare was the front corner ahead of the wheel (lamp and bumper end drawn in by up to 25 cm, the engine bay showing), not the arch over the wheel. Holding points out of the wheel (only inwards to the wheel's outer face, near the wheel) left the corner as it was and brought the stretch back (sedan thin pillar p99 33 to 109-139 %); capping the length of the move was worse still (p99 293-306 %): the material the wrap needs has to come from somewhere. Now the sheet is drawn in only up to `DRAW_IN_ANCHOR` = 0.75 m beside the obstacle and spread evenly between the outline and that anchor; beyond it nothing moves, so the corners and arches stay where the dent put them. A move is also cut where it would enter a front wheel's space (5 cm larger than the wheel); the test checks that the draw-in moves no point into it. (In the offset hit the dent itself pushes 700-950 body points into that space: the barrier stands in front of the wheel.)
- Crossover offset: its worst edges were not draw-in edges: before the draw-in the drawing's own dent already stretched them 220-570 %, at a ridge 5 cm outside the barrier's inner edge near its top (pushed 0.37-0.40 m between neighbours pushed 0.53-0.66 m). Most of it came from the weaker push where the obstacle's face recedes (`recess` in `crumple`); the drawing's crumple leaves it out (on the first draw-in: max 641 to 388 %, p99 145 to 133 %). A smaller dip remains where a point is beside both the barrier's top and its side: the push there depends on two distances, the draw-in follows one.
- Results (drawn sheet before the whole-body bend, max / 99th percentile; before the draw-in in brackets): sedan thin 140.23 / 97.59 % (483.18 / 281.93), sedan offset 206.30 / 90.45 % (262.36 / 177.64), crossover thin 230.95 / 120.59 % (677.54 / 324.11), crossover offset 386.65 / 152.82 % (1500.03 / 280.56). With the bend: 191.90 / 146.78, 243.67 / 122.95, 284.55 / 171.14, 423.94 / 171.31 %. The first draw-in (corners drawn in) gave 99th percentiles of 33, 59, 49, 145 %. An anchor at 0.9 m gives 86 to 125 % but moves the corners of the wide crossover again.
- Realistic limit: with the corners held, a wrap `D` deep over the `L` from the outline to the corner needs at least `sqrt(L^2 + D^2) / L - 1` of stretch even if spread perfectly evenly: thin pillar `L` about 0.75 m, `D` 0.58-0.73 m, so 26 to 40 %. Folds cannot help: here length is missing, not left over. So 5 % / 2 % is out of reach for a deep pillar wrap unless the corners come in; with them held, a 99th percentile of about 40 % is the floor and about 100 % is what this one-pass draw-in reaches.
- Cost (ignored test `drawn_dent_cost`, 40,720 points, Linux container): what the drawing adds to a crushing step 1.30 to 1.52 ms (draw-in 0.67 to 0.85 ms), against 1.6 to 2.2 ms before. Changes: the body's points and the drawing's copy share the crumple's wrinkles (one `smooth_noise` pair per point, `Dent::crumple_both`; the body's points come out bit for bit the same), the profile and the moves are tables per step (no search per point), one `toward` per point, a cheap test before the wheel check.
- Hashes and digests unchanged (two runs): car `6badf3cf6249af1c`, crossover `a9d93ff3589b1ec6` (Linux; Windows `f6fd29d03a5f4fdc`), sphere `d3a9a58b38f4fb59`, physics `616b5caecf5dbdfd`, thin-front `cc663bd44eb00042`, offset-front `f9f6e2a305f6a5d6`; the four recorded physics digests pass.
- Time spent: about 1 hour 50 minutes wall clock. Not delegated.
- Crates used: none new. Borrow-checker redesigns: none. `unsafe` added: none. Panics: none.
- AI-agent mistakes: the first wheel check cut the whole move of a point that was already in a wheel's space, so neighbours jumped (1,427 %); a cap scaled the whole move, push included, which undid the draw-in; an "infinite" anchor (`f32::MAX`) overflowed (`beside * MAX`) and gave 6,530 %; the wheel test first counted the dent's own intrusions as the draw-in's.
- Verification (Linux, Xvfb + lavapipe): fmt, clippy `--all-targets -D warnings`, 270 release tests pass (258 engine, 12 binary). Close-ups at 3 s of both front corners with wheel and arch, D0 / first draw-in / this round, both cars and both scenes (throwaway freeze/camera build, not committed). Not done: Windows.

