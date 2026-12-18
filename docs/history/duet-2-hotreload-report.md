# Report: hot reload of the shader and the mesh (spec 3.6)

Done by Claude Duet on 2026-12-18, against base commit `fa85c0c` (cloned from `https://github.com/arnecto/arngine-rs`). Nothing was pushed.

## Deliverables in this folder
- `0001-Add-hot-reload-of-the-shader-and-the-mesh-spec-3.6.patch`: one commit, `git format-patch -1` on top of `fa85c0c`. Includes the `docs/JOURNAL.md` entry. No asset files are changed by the patch.
- `REPORT.md`: this file.
- `screenshots/`: before/after captures of the scenarios (a) to (e) at 1,000 entities, plus `overview_1000_entities.png` (all nine on one sheet).
- `tools/`: not part of the repository. `make_cube.py` (writes the replacement cube glTF used in scenario c), `hr.sh` (the scenario script), `run_log_1000_entities.txt` (its output for the screenshots here).
- `SHA256SUMS`: checksums of all files above.

Checked on a fresh clone: `git apply --check` and `git am` on `fa85c0c` succeed and give a tree identical to mine; `cargo fmt --check`, `cargo clippy --all-targets` (0 warnings) and `cargo test` (24 tests: the 17 existing plus 7 new) pass; `--ticks 1000 --headless-hash` still prints `d3a9a58b38f4fb59`.

## What was done
- **`engine::hot_reload`** (new module):
  - `AssetWatcher`: `notify::recommended_watcher` (notify 9.0.0) with a recursive watch on the directory from `assets::find_assets_dir()`. The handler closure runs on the watcher thread, stamps each event with `Instant::now()` and sends it through `std::sync::mpsc`. The main thread drains the channel with `try_recv` (never blocks) in `about_to_wait`, before the next redraw. Watcher errors are logged; if the channel disconnects, one error line and hot reload stops.
  - `WatchedFiles::classify_event`: the shader is the exact path `assets/shaders/mesh.wgsl`; the mesh is any `.gltf`, `.bin` or `.glb` file directly in `assets/meshes/` (an edit may touch the glTF, its buffer or both). Editor temp files and other files are ignored. Plain access events (open, read) are ignored so that reading the files during a reload cannot trigger another reload; close-after-write counts as a change. Rename events count for every path they carry, so write-temp-then-rename saves are caught through the target name.
  - `Debouncer`: merges changes and releases a batch once 120 ms have passed since the last change event. It reports the time of the first event of the batch for the latency log. A failed reload simply waits for the next change event; there is no retry loop.
- **Renderer**: `reload_shader()` reads the file and rebuilds the pipeline inside a validation error scope (as before); on any error the old pipeline stays. `reload_mesh()` reloads through the existing glTF loader and replaces the vertex/index buffers and material colour; the instance buffer and the simulation are untouched; a different vertex/index count is fine (index count comes from the new mesh). The bind group layout and the assets directory are now kept in the renderer for this.
- **Better shader errors (cheap)**: when the error scope reports a failure, the first error from `ShaderModule::get_compilation_info()` is added as `line L, column C: <first non-empty line of the message>`. Example: `... mesh.wgsl is invalid: line 1, column 12: Shader 'mesh shader' parsing error: expected identifier, found "{"`. Other pipeline errors fall back to the wgpu error text, collapsed to one line.
- **Logging**: per reload exactly one line: `info: shader reloaded (<ms> ms after change detected)`, `info: mesh reloaded (...)`, or `error: shader|mesh reload failed, keeping the last good shader|mesh: <reason>` (multi-line reasons are collapsed to one line). Latency is measured from the first event of the batch (stamped on arrival) to the new resource being ready (pipeline built, or buffers created and uploads queued).
- **No assets directory / watcher fails**: one `error:` line and the program runs without hot reload. The assets directory is now looked up once in `window::run` and passed to the renderer (it was looked up inside `Renderer::new` before).
- **`find_assets_dir` flake**: I believe the earlier one-off happened because, in my setup, the executable lives outside the repository (`/home/user/target/...`), so the search from the executable always fails and the result depends only on the current directory, which was on a network-mounted folder. Cheap fix made: if nothing is found, the search is repeated twice more after 100 ms. On the owner's Windows layout the executable is inside the repository, so the first search path normally succeeds and the retry never runs. Not reproduced, so the fix is unproven.

## Verification (Linux, Xvfb + lavapipe)
Script `tools/hr.sh`. The program ran in a local copy of the assets (`/home/user/hrtest/assets`), so the repository's assets were never modified; the copy was compared with the original after the run (`diff -r`: identical). Window 800x450, `--entities 1000` (software rendering at 10,000 entities is about 1.4 s per frame, too slow to show "within 1 s" by screenshot). Each screenshot was taken 1.0 s after the change.

| Step | What was done | Result | stderr |
|---|---|---|---|
| base | start | spheres, normal colours (`00_base.png`) | `info: present mode Fifo` |
| a | shader edited in place: final colour inverted | image changed within 1 s (`01_a_shader_inverted.png`) | `info: shader reloaded (233 ms after change detected)` |
| b | shader overwritten with `fn broken( {` | previous (inverted) image kept, no crash (`02_...`) | one `error:` line with line 1, column 12 |
| b | original shader restored via temp file + rename | recovered (`03_b_shader_restored.png`) | `info: shader reloaded (128 ms ...)` |
| c | mesh replaced by a 12-triangle blue cube (`.bin` then `.gltf`, both by rename) | cubes in the new material colour (`04_c_mesh_cube.png`) | `info: mesh reloaded (271 ms ...)` (one reload for both files) |
| d | `slice.gltf` overwritten with truncated JSON | cube kept, no crash (`05_...`) | one `error:` line (`EOF while parsing a value at line 1 column 11`) |
| d | original glTF and bin copied back | spheres again (`06_d_mesh_restored.png`) | `info: mesh reloaded (124 ms ...)` |
| e | shader file deleted | last good shader kept, no crash (`07_...`) | one `error:` line (`No such file or directory`) |
| e | shader copied back | `08_e_shader_restored.png` | `info: shader reloaded (215 ms ...)` |
| end | Esc on the focused window | exit code 0 | |

Reload latency at 1,000 entities: 124 to 271 ms in this run (121 to 211 ms in two earlier runs). 120 ms of it is the debounce; the rest is waiting for the next `about_to_wait` (frames under lavapipe are slow) and the reload itself. These numbers include a slow software renderer and are not real-GPU numbers.

At 10,000 entities (same script, final code), every change was picked up and the same error lines appeared; latency was 135 to 1,457 ms, dominated by the 1.4 s software frame. Screenshots of that run came out black (the capture tool got no image from the slowly drawing window), so none are delivered. Esc there closed the program with exit code 0 after about 3.5 s (two slow frames).

Extra check on the network-mounted working folder (the repository clone itself, 100 entities): appending a line to the shader reloaded it (128 ms). Restoring it with `git checkout` produced one failed reload (`Unable to find entry point vs_main`, almost certainly a half-written file) followed at the next event by a successful reload (122 ms). That is the intended behaviour: keep the old shader, retry on the next change. The file was restored; `git status` shows no asset change.

## Tests (24, all passing)
New in `hot_reload` (7, no GPU or file system): path classification (shader, gltf/bin/GLB, temp files, sub-directories, directory itself), event classification (modify, create, remove, close-after-write counted; open and read ignored), rename from a temp file counts for the target, debounce waits for quiet and measures latency from the first event, slow polling releases on event time, irrelevant changes do not start a batch, a new batch after a release. The 17 existing tests are unchanged and pass.

## Time spent
About 15 minutes wall-clock (15:15 to 15:30 UTC), including reading, the Linux runs and this report.

## Crates
No new crates. `notify` 9.0.0 used for the first time (it was already in the decision log). Also used: wgpu 31.0.1 (`ShaderModule::get_compilation_info`, `CompilationMessageType`), pollster (to wait for the compilation info), and the existing set.

## Borrow-checker design changes
None. The `App` keeps the watcher and the renderer in separate fields; `poll` returns an owned `ReadyChanges` value, after which the renderer is borrowed mutably for the reload.

## `unsafe`
0 blocks added.

## Panics or failures
None. No `unwrap()` outside tests (`unwrap_or_default` only).

## My own mistakes
- The first version stamped events with the main-thread poll time. With slow frames a steady stream of edits never looked quiet, and at 10,000 entities one batch waited 6.7 s. Found in the 10,000-entity run; fixed by stamping events on the watcher thread, with a unit test (`slow_polling_releases_on_event_time`).
- The first improved shader error took the first line of the compiler message, which is empty, so the line ended after the column number. Fixed to use the first non-empty line.
- No invented or outdated APIs reached the compiler; I read notify 9.0.0 (`recommended_watcher`, closure `EventHandler`, `Watcher::watch`, `RecursiveMode`, event kinds from notify-types 2.3.1) and wgpu 31.0.1 (`CompilationInfo`) before writing. Clippy was clean on the first build.

## Surprises
- inotify events also arrived for the network-mounted folder.
- `get_compilation_info` messages start with an empty line and include a source excerpt with box-drawing characters, so they need trimming for a one-line log.

## Not verified
- Windows (ReadDirectoryChangesW backend, editors such as VS Code or Notepad that save in different ways). The code has no platform-specific branches; the classification compares full paths built from the same root as the watch, which is how notify reports them on both platforms.
- Real-GPU latency.
- The `find_assets_dir` retry against the original flake (could not reproduce it).
