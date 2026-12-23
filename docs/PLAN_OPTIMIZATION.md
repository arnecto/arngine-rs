# Plan: engine optimization

Status: proposal for the owner, 2026-12-22, written on `main` (81275fc). No engine code was
changed. Measurements used a throw-away copy of the sources with timers added (outside the
repository). Numbers are **measured** unless marked **(estimate)**.

This plan does not repeat level of detail: see `docs/PLAN_LOD.md` on `feature/lod-plan`.

**Owner's decision (2026-12-22, passed on by the session that started this work):** O1, O2a,
O2b and O3a are approved. No `rayon` and no other new crate for now; after O3a, bring O3b back
with measured numbers (rendering first, not the simulation). Implementation starts only after
`feature/car-crossover` is in `main`. Measuring overlaps LOD step L3 and is done once.

## Summary

1. The engine's own code is single-threaded. The machine has 8 cores (i3-N305).
2. Idle car scene: 7 to 8 ms a frame (`--no-vsync`), limited by the GPU (6.5 to 7 ms). Not a
   problem today.
3. Crash frames are the problem: the renderer rebuilds the car's meshes in **20 to 34 ms on
   one core** (up to 44 ms). The simulation's crushing step is 5 to 10 ms; rapier is under
   1 ms of it.
4. Loading is 1.0 to 1.2 s before the window; every R (reset) costs about 0.4 s of it again.
   Most of it is two single-threaded geometry passes.
5. Recommendation: (O1) measuring built into the engine, together with LOD step L3; (O2) load
   and reset; (O3) the crash rebuild, with `rayon` if you approve it. O2 and O3 wait for the
   multi-car branch to reach `main`.

## 1. What uses several cores today

| Part | Today |
|---|---|
| Window loop, fixed steps, rendering | one thread |
| Deformation (`car.rs`, `damage.rs`, `lattice.rs`, `paint_damage.rs`) | one thread |
| Mesh rebuild and normals (`car_renderer.rs`, `shading.rs`) | one thread |
| Asset and model loading, mip generation | one thread |
| rapier | `enhanced-determinism` only; no `parallel`, no `simd8` |
| Audio | `kira`'s own thread; the device is opened on a helper thread |
| Hot reload | `notify`'s own thread, events handled on the main thread |
| GPU driver, `wgpu` | their own internal threads |

There is no job system, thread pool or `rayon` dependency of our own.

## 2. Measurements

Reference machine, release build of 81275fc, 1280x720, `--car`, 600 frames. The machine was
not fully quiet: a browser used 30 to 60 % of the CPU, and another session ran `cargo check`
during the first build. Runs were alternated; treat differences under about 20 % of p99 as
noise.

### 2.1 Frame time (ms), uninstrumented build, two runs each

| Scene | average | median | p95 | p99 |
|---|---|---|---|---|
| default (idle) | 7.8 / 7.2 | 6.7 / 7.0 | 14.3 / 10.4 | 22.6 / 11.7 |
| `test-thin-side` | 8.1 / 8.5 | 7.3 / 8.1 | 14.4 / 11.5 | 34.0 / 23.6 |
| `test-thin-front` | 9.7 / 8.1 | 9.1 / 7.9 | 13.9 / 10.7 | 29.6 / 21.8 |
| `test-offset-front` | 8.4 / 8.1 | 7.9 / 7.6 | 11.5 / 11.1 | 28.0 / 26.3 |
| default, `--no-shadows` | 5.2 | 4.9 | 9.0 | 15.1 |

- With vsync: median 16.6, p95 26 to 27, p99 50 to 65 (300 frames). The first frames (first
  full mesh build, about 30 ms) are inside these percentiles; how much of the p99 they are was
  not separated.
- Sphere slice, 10,000 entities: 75 ms average, 37 ms with `--no-shadows` (one run each;
  GPU-bound). It is the fixed comparison scene; no change is proposed for it.

### 2.2 One frame of the car scene

| Part | idle | crash frame |
|---|---|---|
| Waiting for the GPU (frame serialised to measure it) | 6.5 to 7.3 (4.3 with `--no-shadows`) | same |
| CPU: encode, submit, present | about 1.8 | about 1.8 |
| Mesh rebuild, total | none | **20 to 34 average, 44 worst** |
| of it: body normals | | 3 to 25 (a full one is about 20) |
| of it: lattice normal turns | | 1.5 to 3.5 |
| of it: `write_buffer` calls | | 3 to 8 (16 worst) |
| of it: vertex writing and the under-hood, underbody, gear meshes (the remainder) | | about 10 to 20 **(estimate, by subtraction)** |

A crash has 4 to 6 frames with a rebuild. They, plus 5 to 10 ms of simulation and the GPU,
exceed the 33 ms of the 30 fps target.

### 2.3 One simulation step (ms)

| Part | ordinary step | crushing step |
|---|---|---|
| whole step | 0.1 to 0.7 | 5 to 10 (p99), 10 to 20 worst |
| rapier | 0.1 to 0.5 | same |
| `Dent::crumple` over all body points | | 1.5 to 3.5 |
| lattice bend | | 1.3 to 1.7 |
| engine, wheels, parts (`damage_systems`) | | 0.5 to 2 (9 worst) |
| paint damage, creases | | about 0.5 |
| collision hulls | | up to 2.4 |

### 2.4 Loading, memory, build

| What | Measured |
|---|---|
| Model and car build before the window | 1.0 to 1.2 s |
| of it: model (`car_model::load`) | 0.83 to 0.86 s, nearly all nearest-triangle searches |
| of it: one `CarSim` build (also every reset: R, Enter, scene load) | 0.37 to 0.42 s, of which `crease::cut` 0.32 to 0.36 s |
| Renderer creation | 0.5 to 0.9 s |
| Peak working set | 372 to 385 MB windowed, 29 MB headless |
| Clean release build | 11 min (another `cargo` was running); 17 min with full LTO |
| Release rebuild after an engine change | about 1 min |
| `--physics`, 10,000 spheres | about 19 ms a tick |

Memory is mostly GPU and driver (the integrated GPU shares the RAM). It is not a target.

### 2.5 Three experiments

| Experiment | Result |
|---|---|
| Full LTO, one codegen unit | average frame 5 to 10 % lower in crash scenes, p99 and crash rebuild within noise, loading unchanged; binary 17.0 instead of 18.9 MB; hashes unchanged. Not worth 6 more minutes a build now. |
| Naive threads (`std::thread::scope` for each loop) | crumple got **slower** (14 to 23 ms per crash run with 8 threads); body normals a little faster. Starting threads costs as much as these loops. Fine-grained work needs a thread pool. |
| Same, for one coarse job (follower search at load) | 270 to 320 ms -> 55 to 80 ms on 8 threads, same hash; loading 1.1 -> 0.86 s. |

## 3. What other engines do, and what fits here

| Technique | Where | Here |
|---|---|---|
| Job system with worker threads and task dependencies | [Unreal Tasks](https://dev.epicgames.com/documentation/unreal-engine/tasks-systems-in-unreal-engine), [Unity jobs](https://docs.unity.com/en-us/engine/6000.0/manual/scripting/programming-distribute-work-threads/job-system/overview), [Godot WorkerThreadPool](https://docs.godotengine.org/en/stable/classes/class_workerthreadpool.html) | **Yes, in its smallest form:** a pool used for data-parallel loops and independent meshes. No task graph yet. Godot warns that cheap tasks lose; we measured that. |
| Parallel render command encoding | [Bevy #9172](https://github.com/bevyengine/bevy/pull/9172) | No: our encoding takes 0.2 ms. |
| Render on its own thread, one frame behind | [Bevy pipelined rendering](https://docs.rs/bevy/latest/bevy/render/pipelined_rendering/index.html) | No for now: it would only overlap the 5 to 10 ms of simulation, adds latency and needs a copy of the car state. |
| Deformation or skinning on the GPU | [Unreal Skin Cache](https://dev.epicgames.com/documentation/unreal-engine/skeletal-mesh-rendering-paths-in-unreal-engine), [Deformer Graph](https://dev.epicgames.com/documentation/unreal-engine/deformer-graph-in-unreal-engine) | Later, and only the lattice bend. The simulation must keep computing every point on the CPU (hash, collision). |
| Fewer copies on upload | [`Queue::write_buffer_with`](https://docs.rs/wgpu/30.0.2/wgpu/struct.Queue.html), [`StagingBelt`](https://docs.rs/wgpu/30.0.2/wgpu/util/struct.StagingBelt.html) | Yes, small and cheap (O3a). `write_buffer` allocates new staging memory each time. |
| Instancing, frustum and occlusion culling | [Godot MultiMesh](https://docs.godotengine.org/en/stable/tutorials/performance/using_multimesh.html), [Unreal culling](https://dev.epicgames.com/documentation/unreal-engine/visibility-and-occlusion-culling-in-unreal-engine) | Instancing exists where meshes repeat. Culling is not worth it with 1 to 4 cars and a few boxes. |
| Background asset streaming | [Godot background loading](https://docs.godotengine.org/en/stable/tutorials/io/background_loading.html) | No: the assets are a few MB; make loading fast first. |
| Built-in profiler with CPU and GPU tracks | [Unreal Insights](https://dev.epicgames.com/documentation/unreal-engine/unreal-insights-in-unreal-engine), [Bevy profiling](https://github.com/bevyengine/bevy/blob/main/docs/profiling.md) (Tracy) | Own phase timers first (O1). Tracy would be a new crate. |
| Parallel physics | [rapier determinism](https://www.rapier.rs/docs/user_guides/rust/determinism): `parallel` may be combined with `enhanced-determinism`, with results identical to serial | No: rapier is under 1 ms in the car scene, and spec 3.11 keeps the sphere scene single-threaded for the C++ comparison. |

**Rule for determinism.** Only loops in which each element is computed from data nobody is
writing, with results placed by index, may run in parallel. No sums of floats across threads
(their order is not fixed). The three hashes are checked after every step, with 1 and with 8
threads.

## 4. Steps

Each step ends as `CLAUDE.md` asks (fmt, clippy `-D warnings`, release tests, hashes, window
smoke test, journal) and is compared with the step before by alternated runs.

| # | Step | Expected gain | Size (estimate) | Risks | Who | When |
|---|---|---|---|---|---|---|
| O1 | **Measuring in the engine**, merged with LOD step L3: a `--profile` flag printing per-phase times (step, rebuild, upload, encode, load), triangle and draw counts, percentiles with warm-up frames reported apart; a headless benchmark of a crash. Later GPU times by timestamp queries. No new crate. | none by itself; every later number becomes repeatable | 250 to 350 lines | low; `window.rs`, `car_renderer.rs` are shared with multi-car | Sonnet | after multi-car is in `main` |
| O2a | **Parallel nearest-triangle searches** at load (`car_model.rs`), `std::thread::scope`, no new crate | model load 0.85 -> about 0.35 s **(estimate**; one of the searches measured 300 -> 65 ms) | about 80 lines | low; results ordered by index | Sonnet | after multi-car |
| O2b | **Build the creased surface once per car type** and reuse it on reset (multi-car step 9 already plans this cache; do it there, not twice) | reset 0.4 s -> under 0.1 s **(estimate)**; start 0.35 s less with `--scene` | about 100 lines | the cache must not keep damage; hash checks it | Sonnet | with multi-car step 9 |
| O3a | **Cheaper rebuild on one core:** write vertices straight into preallocated or mapped memory (`write_buffer_with`); skip meshes whose inputs did not change (gear, interior, parts, under-hood) | 3 to 8 ms of a crash frame **(estimate)** | 200 lines | a mesh left stale: compare screenshots | Sonnet | after multi-car |
| O3b | **Rebuild in parallel:** each mesh (looks, lining, bay, underbody, gear, parts, windows) made into its own buffer on a pool; normals in chunks; upload stays on the main thread. Needs `rayon` (decision 1) | rebuild 20 to 34 -> 8 to 12 ms **(estimate, not measured; uneven jobs and memory bandwidth may give less)** | 300 to 400 lines, mostly splitting `update_body` | borrow redesign in `update_body`; `Shading` must become shareable | Opus for the design, Sonnet for the rest | after O1 and O3a |
| O4 | **Parallel crushing loops** (crumple, lattice bend, normal turns) on the same pool | about 2 to 3 ms of a crushing step **(estimate)** | 80 lines | determinism; follow the rule above | Sonnet | after O3b |
| O5 | **Only if crash p99 is still over 33 ms:** spread one rebuild over two frames (skin first, the rest next), or apply the lattice bend in the vertex shader | unknown until O3b is measured | 150 / 400 lines | one frame of visible mismatch; shader and shadow passes | Sonnet / Opus | last |

**O3a result (2026-12-23): tried and reverted.** Skipping meshes with unchanged inputs gained
0 to 1 ms of a 10 to 20 ms rebuild (every crash rebuild bends the car), and `write_buffer_with`
was no faster than `write_buffer`. The estimate of 3 to 8 ms was wrong. Details in the journal.

**O3b probe (2026-12-23, throwaway copy, `std` threads, nothing in the repository):** on the
two-car crash scenes 4 threads rebuild a car in 9 to 15 ms against 11 to 18 ms today, about
1.5 to 3 ms less; on the one-car scene about 1 ms more; 8 threads are worse than 4. The 8 to
12 ms estimate was not reached. Against its own one-thread time 4 threads save only 2 to 5 ms,
and the split itself cost about 3 ms (cause not established). Starting scoped threads cost a
median 0.8 ms a scope (4 threads, 3 scopes a rebuild); a persistent pool (`rayon`) might save
1 to 1.5 ms of that (estimate, not measured in the game). Uploads and part normals, a quarter
to a third, stay sequential. Production effort 300 to 400 lines. Recommendation: do not adopt
`rayon` for O3b on this evidence.

**Later option, noted 2026-12-23 at the owner's earlier suggestion (not approved, not to be
built now):** on strong PCs, compute the visible deformation (bent positions and normals) on
the GPU. It is picture only: the simulation state, its hashes and the collision hulls stay on
the CPU. Compare it with CPU threads (O3b) once O3a has numbers; the reference machine's GPU
already limits the frame, so it needs a stronger machine to judge. No new crate is needed
(wgpu compute or vertex shaders).

Not proposed: LTO (revisit for a release build), render thread, parallel command encoding,
culling, parallel rapier, changes to the sphere slice.

Order against other work: the multi-car session is changing `car.rs`, `car_model.rs`,
`car_renderer.rs`, `window.rs` and `editor.rs`, so no step here should start before it is in
`main`. LOD steps L1 and L2 are independent. LOD lowers the cost of cars far away, not of the
crash in front of the camera; O3 is what addresses that one.

## 5. Decisions for the owner

1. **Add `rayon`** (O3b, O4; a decision-log row). Recommended: yes. A safe pool of our own
   that borrows local data is not possible without `unsafe`, and starting threads for each
   loop was measured to cost more than it saves.
2. **Which steps to start** and whether to wait for multi-car. Recommended: O1, O2a, O2b,
   O3a, then decide on O3b from O1's numbers.
3. **One frame of visual lag** (O5): decide only if needed.
4. **LTO:** recommended no for now.
5. **`--frames` percentiles without warm-up frames** (O1): recommended yes, with both printed,
   so older numbers stay comparable.

## 6. Not verified

- The split of the rebuild's remainder (vertex writing against the other meshes' normals).
- Scaling of a real thread pool on this machine, and `rayon` itself.
- The cause of the vsync p99 of 50 to 65 ms.
- GPU time by pass; shadow cost was only seen as the difference with `--no-shadows`.
- Frame times of the multi-car branch with two cars, and Linux.
