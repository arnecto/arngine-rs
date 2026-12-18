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
