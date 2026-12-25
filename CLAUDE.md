# arngine-rs

A full game-engine project in Rust that is also an experiment: how well does Rust fit game-engine development with AI coding, compared with C++. Read `docs/EXPERIMENT.md` (slice spec = first milestone, metrics, crate decisions) and `docs/JOURNAL.md` (history) at the start of a session. Do not read or depend on ARNSF/ARNgine (separate C++ projects). Treat structure decisions as long-lived.

## Rules
- All repository files in English (code, comments, docs, journal, commit messages). Chat with the owner in Ukrainian.
- Commit per agreed step. The public GitHub remote `arngine-rs` exists; push only when the owner asks.
- Work beyond the slice spec is allowed once planned with the owner. Ask before big or hard-to-reverse choices (new crates not in the decision log, architecture changes).
- Keep usage in mind: small steps, one subsystem per session, light process.
- Append a short entry to `docs/JOURNAL.md` after every work session (template inside).

## Delegation (owner's standing instruction)
- Implementation work (writing or changing engine code) goes to separate Sonnet coder agents (`standard-worker`), not into the main session, to save main-session context. Follow the `model-router` skill for the brief and for escalation.
- Briefs to coder agents are written in English, self-contained (spec section, files, crate versions, acceptance checks, the rules in this file), and ask for an English report.
- Coder agents write everything in the repository in English (code, comments, docs, journal entries).
- The main session talks to the owner in Ukrainian, plans, reviews, and verifies the result (fmt, clippy, run, resize/close smoke test) before reporting it. Do not report "done" on an agent's word alone.
- Tiny edits (a few lines) stay in the main session; spawning an agent costs more than it saves there.
- Journal: note which steps were delegated, since it affects time and mistake metrics. Agent mistakes still count under metric 9.

## Rust workflow
- Loop: `cargo check` -> `cargo clippy` -> `cargo test`. Fix warnings, do not silence them.
- Crate APIs move fast (wgpu, winit). Do not rely on memory: read the exact version's source in `~/.cargo/registry/src/` or its docs (`cargo doc`, docs.rs) before writing calls. Versions are pinned in `Cargo.lock`.
- Also run `cargo fmt --check` before finishing a step.
- No `unwrap()` in non-test code: use `?` with a typed error, or `expect("reason")` for true invariants. A broken asset or shader must never panic (see hot reload in the spec).
- Avoid needless `clone()` and `String` allocations in per-frame and per-tick code; borrow instead.
- No async runtime. Use `pollster` only to block on wgpu setup; do not mix blocking and async code.
- Prefer safe code. Every `unsafe` block needs a `// SAFETY:` comment and an entry in the journal.
- If the same compile problem fails 3 rounds in a row, stop, describe it in the journal (metric 10), and ask the owner.
- When the borrow checker forces a design change (not a local fix), record it in the journal (metric 7).
- Record every AI mistake worth noting (invented API, outdated usage, wrong assumption) in the journal (metric 9).
- New crate: add a row to the decision log in `docs/EXPERIMENT.md` with the reason.

## Layout
The engine and the car code are separate crates (`docs/PLAN_ENGINE_SPLIT.md`, done through step 7).
- `crates/engine`: library, car-free and independent of `cars` (`boundary.rs` tests it): the window loop, the `app::App` trait a program implements, input actions, GPU setup, scene renderer and shadows, assets, audio, cameras, the physics world (`world.rs`: ground, static props, object ids, events; a module runs in its step as a `world::System`), level files and zones, the engine's own scene with its program (`scene.rs`, `scene/`), which modules add to (`scene::SceneModule`), the game API (`game.rs`), the editor base and its panels.
- `crates/cars`: library on top of `engine`, optional for a game: the car simulation, deformation, parts, debris, paint and glass, the car layer of the renderer, the car module of the engine's scene (`car_module.rs`), car editor sections and scene files.
- `crates/script`: library on top of `engine`, optional for a game: the safe machine that runs Luau scripts (`docs/PLAN_SCRIPTING.md`, step L1 done). The only crate with Lua and C++; it knows no cars, and `engine` knows nothing of it.
- `crates/slice`: binary (arguments, folders, sound binding) and the sphere demo of the vertical slice, both run by the engine's window.
- `assets/`: models, meshes, shaders, car data and sounds loaded at runtime (shaders, meshes and car data hot reload).
- `scenes/`: scene files of the car scene.
