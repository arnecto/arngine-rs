# Plan: games in Lua

Status: accepted by the owner with every recommendation of section 7 (2026-12-25). **L1 is done** (`crates/script`); section 8 has its numbers and what this plan had wrong. **L2 is done** (`engine::calls`, `docs/SCRIPT_API.md`; section 9). **L3 is done** (`script::ScriptGame`, `arngine --play`, `examples/goal`; section 10). **L4 is done** (saved scripts are taken over while the game runs, `require`; section 11). **L5 is done** (Play and Stop in the editor of `arngine`, the licence script; section 12). **Camera and mouse for games are done** (decision 7, 2026-12-26: `look`, `capture_mouse`, `set_camera`, `direction`, `show_crosshair`, mouse buttons as keys of actions; `examples/first-person`). The next is L6.

Decided before this plan: a game is written in Rust, in Lua, or in both together. Someone without Rust makes one with the ready `arngine.exe`: new project, write a script, Play; saving a script reloads it. A broken script never ends the program, its error goes to the console. Cars stay an optional module and `crates/engine` car-free.

## 1. Recommendation in short

- **Luau** (the Lua dialect of Roblox, MIT) through **`mlua` 0.12.3**, in a new library crate `crates/script`. `crates/engine` gets no Lua and no C++.
- **A script is one more `Game`.** `ScriptGame` implements the trait that Rust games implement, so window, headless tests, pause, save and editor work unchanged.
- **One list of calls**, plain Rust data in the engine, says what a script can call. Each row calls the method of `Tick` that Rust games use. A test fails when a public method has no row and no stated reason, so the two APIs cannot drift apart unnoticed.
- Eleven steps. After L5 a person without Rust can make, play and fix a small game.

## 2. Choice of Lua

Facts read on 2026-12-25 from crates.io and the published sources. Nothing was compiled.

| | Luau (`mlua`, `luau`) | Lua 5.4.9 (`mlua`, `lua54` + `vendored`) | LuaJIT 2.1 (`mlua`, `luajit` + `vendored`) | `omnilua` 0.7.6, pure Rust |
|---|---|---|---|---|
| Language | Lua 5.1 with `+=`, optional types, `continue`, a built-in 3-part `f32` vector | The Lua of most books; integers and floats | Lua 5.1 | Lua 5.1 to 5.5 |
| Built from | about 78,000 lines of C++, 74 files | about 29,000 lines of C | C and assembler, own build script | Rust only |
| `pairs` over text keys | Same order in every run: no seed in the hash of a table | **Differs from run to run**: the seed is made of the time and addresses | Seeded at random by default | Not checked |
| Endless loop | Interrupt at loops, calls and inside text patterns; `mlua` can arm it from another thread at no cost while unarmed | Hook every n instructions, not inside C functions such as text patterns | Hooks are not seen by compiled loops (default build) | Instruction limit built in |
| Files, OS | No `io` or `package`; `os` has only time functions | Must be left out by us | Same, and `ffi` must go | Can be compiled out |
| Bytecode loaded from text | Not possible once `mlua` is told "text only" | Same setting needed | Same | Not checked |
| Upkeep | `mlua`: 11 million downloads, since 2019, last release 2026-11-22 | same | same | First release June 2026, one author, a machine-assisted port of C Lua |

**Luau.** Repeatable table order is what the fixed step needs, the interrupt covers cases that Lua 5.4 leaves open, and its vector is our `Vec3`: no conversion and no garbage. Cost: C++ in the build, and small differences from "book" Lua (for example, no `goto`).

**Fallback.** If L1 fails on build or cost: Lua 5.4 through the same `mlua`, with keyed `pairs` replaced by a sorted one. `omnilua` is the one to look at again in a year: no C++, and it can lend a borrowed world as `mlua` does. `piccolo` 0.3.3 (June 2024) calls itself experimental. `luars`, `ruau` and `luaur` are young or little used. Rhai is not Lua.

**What it adds.**

- `Cargo.lock`: `mlua`, `mlua-sys`, `luau0-src`, `bstr`, `maybe-dangling`; the rest is there already. All five are to be checked by the licence script; `mlua` and Luau are MIT. `libm` 0.2.16 (already locked) becomes a direct dependency of `crates/script`.
- Build: the first C++ compiled on Windows. It needs the C++ build tools of Visual Studio, which Rust's MSVC toolchain needs for its linker anyway; on this PC the compiler is installed. The CI images should have one (not checked). Players need nothing: with the static runtime of `package.ps1`, `cc` passes `/MT`. **Build time is not known**; L1 measures it. Only programs that use `crates/script` pay it.
- `unsafe`: none in our code (section 3.3). `mlua` contains a lot and says itself that bugs are likely left.
- `tools/third-party-licenses.ps1` lists normal dependencies only. Luau's source arrives as a **build** dependency, so its licence would be missed. L5 fixes that before a release.

## 3. Design

### 3.1 Crates

| Crate | Gets |
|---|---|
| `engine` | The list of calls, without any Lua type (`game/calls.rs`), and the small additions of 3.8 |
| `script` (new library: `engine`, `mlua`, `libm`) | The Lua machine, `ScriptGame`, `Scripts` for Rust games, reload, error texts, the generated reference and type file |
| `cars` | Its own rows for the list (`drive`, `driven_car`, `car_speed`). It does not know that Lua exists |
| `arngine` | Depends on `script`, and on `cars` behind a feature (decision 5) |

Refused: Lua inside `engine` behind a feature (every engine build and CI run would carry it, and `mlua` types would leak into the engine); one binding crate for each module (cars would need a second crate for three functions).

### 3.2 One API

```rust
// engine, no Lua type anywhere
pub struct Call {
    pub name: &'static str,                    // "apply_impulse": the name of the Rust method
    pub help: &'static str,
    pub takes: &'static [(&'static str, Kind)],
    pub gives: &'static [Kind],
    pub run: Run,
}
pub enum Run {
    Ask(fn(&Tick, &[CallValue]) -> Result<CallValue, Error>),     // allowed everywhere
    Do(fn(&mut Tick, &[CallValue]) -> Result<CallValue, Error>),  // refused in `ui`
}
// trait game::Module: fn calls(&self) -> &'static [Call] { &[] }
```

- `CallValue`: nothing, bool, number, text, vector, an id with its sort (object, timer, sound, emitter), list, named fields.
- Lua uses the Rust names: `cx.remove(id)` is `game.remove(id)`. A module's calls are under its name: `cars.drive(...)`. No second spelling.
- From the same list come the reference `docs/SCRIPT_API.md` and the type file that gives completion in VS Code; a test keeps both up to date.
- Rust only, each with its reason in the list: `raw_ui`, effect behaviours (a Rust function per particle), effects built in code (scripts use effect files).
- A new engine feature for games is finished only when it has its row.

### 3.3 How a call reaches the engine

A `Tick` is borrowed for one step, and Lua functions live longer. `mlua`'s `scope` lends one Rust function for the length of a step; the functions in `game` are short Lua wrappers that call it with the number of their row. That is safe code, and a function kept by a script after the step gives an error instead of touching freed memory. The other way, a raw pointer kept during the call, is faster but needs our own `unsafe`; only if L1 shows that the safe way is too slow, and then as a question to the owner.

Ids are plain values in Lua (light userdata holding sort and number): they compare, work as table keys in a repeatable order, and a timer passed as an object is an error.

### 3.4 A script

```lua
-- scripts/main.luau
local Main = {}
function Main:start()
    self.state.left = 0
    for _, object in game.objects() do
        if game.is_movable(object) then self.state.left += 1 end
    end
    game.start_timer(30, "time up")
end
function Main:zone_entered(zone, object)
    if zone == game.zone("goal") and game.is_movable(object) then
        game.remove(object)
        self.state.left -= 1
    end
end
function Main:timer(name) self.state.over = name == "time up" end
function Main:tick()
    if game.pressed("restart") then game.restart_level() end
end
function Main:ui()
    ui.panel("top", function() ui.title(`Left: {self.state.left}`) end)
    if self.state.over then ui.panel("centre", function() ui.button("restart", "Again") end) end
end
return Main
```

| Handler | When (order as in `game.rs`) |
|---|---|
| `start` | The level stands at its beginning, also after a restart |
| `zone_entered`, `zone_left`, `impact`, `contact_began`, `contact_ended`, `timer`, `module_event` | The events of the step before |
| `tick` | Once in every step, after the events; `paused_tick` while paused |
| `ui` | Once in every **step**, after `tick`. What it shows is kept as a list and drawn in every frame, so a fast screen does not run more script. It can ask but not command |

- A handler with an unknown name (`on_tik`) is a warning with its line.
- Each start of a level gets a fresh Lua machine from the already compiled scripts, so a restart equals a first run. What must outlive a level goes through `game.save`.
- Timers carry a name, not a function: a function would be lost by a reload.
- Keys are data in `project.json`: `"actions": {"jump": ["Space"]}`.

### 3.5 Files, and scripts on objects

- Scripts are in the folder `scripts` of a project, beside `levels` and `assets`. `scripts/main.luau` is the script of the game. A project without it stays what it is today.
- `require("parts/score")` finds files in `scripts/` only; no absolute path, `..` or link out of it.
- An object or a zone of a level can have one script. Each gets an instance with `self.object`, `self.state` and `self.values`; it hears only events about itself. Order: `main`, then the objects in the order of the level, then spawned ones. In the level file: `"script": {"file": "door.luau", "values": {"height": 3}}`.
- A script declares its values with defaults (`Door.values = {height = 2}`); the inspector shows them, the level stores only those that were changed.
- **Level format:** a new optional field, beside `model`, not a property (`object::Value` is a small copyable value without text). Level files refuse unknown fields, so a level that uses scripts is written as version 4 and an older program says "newer version". Levels without scripts stay version 3, byte for byte.
- A missing script is a console error and the object works without it; its entry in the level is kept.

### 3.6 Repeatable runs

| Source of difference | Answer |
|---|---|
| Clock, date | `os` is removed; `game.time()` is the time of the simulation |
| `math.random` (seeded by the time) | Removed; `game.random()` from the engine's seeded generator, the same in Rust |
| `sin`, `cos`, `exp`, `log`, `math.pow` and `vector.angle` differ between Windows and Linux | Replaced by `libm`. The compiler must also be told that `math` may change (`set_mutable_globals`), or the replacement is silently ignored; `set_disabled_builtins` is not enough (section 8) |
| `x ^ y` cannot be replaced | Exact on one system; between systems only `^2`, `^3` and `^0.5` written as numbers are sure. The reference says: use `math.pow` |
| Tables and functions as keys of `pairs` | Order by address: the reference warns. Ids, numbers and texts are repeatable |
| Memory use, weak tables | `collectgarbage` and `gcinfo` are removed; weak tables are documented as not repeatable |

`self.state` can be added to the hash of the state (L10). Recorded and network runs switch reload off and compare the scripts' texts first.

### 3.7 Safety

- Removed: `require` of `mlua` (it reads any file), `loadstring`, `os`, `getfenv`, `setfenv`, `collectgarbage`, `newproxy`. Then `Lua::sandbox(true)`: libraries are read-only. Scripts are loaded as text only. There is no way to a file, the network or a program except the rows of the list.
- Memory: 64 MB for all scripts; more is an error in the script.
- Endless loop: a watchdog thread arms the interrupt when a step's scripts take over 1 s (5 s while loading), and again until they return, so that `pcall` in a loop cannot hide it. Time decides only **that** a script is stopped, never what a running one computes.
- Deep recursion: Luau stops at 200 nested calls through Rust. L1 checked that this fits the 1 MB stack of the main thread on Windows; for debug builds only because the C++ is optimized there too (section 8).
- **Remaining risk:** good protection from mistakes, reasonable from a stranger's project, no guarantee: Luau is C++ and `mlua` has much `unsafe`. The README should say so.

### 3.8 Errors and reload

- An error is **one** console line with file, line and a short trace. That script stops until it is saved again or the level restarts; the others and the simulation go on. While playing, a small panel says that a script has stopped.
- On save (after the 120 ms pause that shaders have): compile first. If that fails, the old script goes on. Else, between two steps: a new machine, the new code, and `self.state` copied into it. If the first run of the new file fails, the old machine stays.
- `self.state` holds plain values only: numbers, text, bools, vectors, ids, tables of them. Something else there is reported by name and dropped. Locals of a file start anew. `start` is not called again; R restarts.
- Engine additions that Rust games get as well:
  - `Program`: a project's own `assets` as content folder (today only `Folders::content` has it, and a game takes sounds from the program's assets), and actions from data.
  - `Tick::random`, and `Tick::sound(file)`, which reads a file at first use as `spawn` does.
  - A watched folder of the game and `Game::files_changed`, called between steps.

### 3.9 Rust and Lua in one game

```rust
struct Wreck { scripts: Scripts<Rules>, rules: Rules }

let scripts = Scripts::new("scripts")
    .function("add_score", |rules: &mut Rules, _cx, args| { rules.score += args.number(0)?; Ok(().into()) });
// in Game::event and Game::tick:
self.scripts.event(cx, event);
self.scripts.tick(&mut self.rules, cx);
// Rust asks Lua:
self.scripts.call(&mut self.rules, cx, "wave_size", &[3.into()])?;
```

The game's functions are in Lua under `rust.*`, with the same values and errors as the list. The Rust game stays in charge and decides when scripts run. `ScriptGame` is this with nothing of its own.

### 3.10 Editor

- **Play** runs the project's game, **Stop** puts the level back as edited. Today `arngine` runs a scene without a game, and a game does not hear that its level was edited (a gap that `wreck-minute` lists); L5 solves both.
- Asset browser: a folder `scripts`, "New script" from a template. Files open in the author's own text editor, chosen in the settings (first VS Code, then Notepad). Never through the system's "open": on a PC with Lua installed that could **run** the file. A code editor inside the engine is still not proposed (`PLAN_EDITOR_FULL.md`, D2).
- Inspector: a section Script with the file and its values, with undo. Console: a click on an error opens the file at its line.

### 3.11 Speed

One step has 16.7 ms, most of it for physics and drawing. **Goal, not a measurement:** 100 object scripts with a few calls each in under 1 ms on the reference PC. L1 measures the cost of an empty call, of `game.pose`, and of 100 ticks. The console warns, once per level, when scripts take over 4 ms in a step. Heavy loops over many things belong in Rust. The Luau JIT stays off: more C++ and more risk for a need nobody has shown.

### 3.12 What Lua will not have at first

(Camera and mouse are there since 2026-12-26.) What Rust games lack too: control of the camera beyond `follow`, mouse, gamepad, pictures in the UI, breakable objects. Lua gets each when the engine does. **Without camera and mouse (G5 of `PLAN_ENGINE_GAPS.md`) Lua games are limited to following an object, pushing things, zones, and cars after L9.** See decision 7.

## 4. Steps

Each is one agent session and one commit. Checks of **every** step: fmt; clippy `-D warnings` with and without default features; `cargo test --release --workspace`; recorded hashes unchanged; `--frames 120` of `slice --car`, `wreck-minute` and `arngine` exit 0; journal entry. "Try" is for the owner.

| # | Step | Model | Try | Accepted when |
|---|---|---|---|---|
| L1 | **Trial and safe machine**: `crates/script`, limits and removals of 3.7, lending a context (3.3), error texts | **Opus** | Run the example program on your own `.luau` file: a typo, `while true do end`, a table that grows for ever; each ends with file and line | A test for each removal and limit, also inside `pcall` and in a debug build; no `unsafe` of ours; build time (clean, and the CI jobs), program size and call costs in the journal; CI green on both systems (needs a push, which the owner allows). **Stops and asks** if a clean build grows by over 2 minutes or a call costs over 2 microseconds |
| L2 | **List of calls** in the engine, `Tick::random`, `Tick::sound`; the reference page made from it | Sonnet | Read `docs/SCRIPT_API.md`: is each call clear? | Every public method of `Setup`, `Tick`, `Ui` and `Panel` has a row or a reason, by test; each row is called once in a test; no Lua type in `engine` |
| L3 | **`ScriptGame`**: handlers, input, timers, `ui`, saves; `arngine --play <project>`; a sample project "Goal" (3.4) | Sonnet | Play the sample; change a number in its script and start it again | The sample is won headless; the same input gives the same hash twice; the same game in Rust gives the same hash; `ui` cannot command; every kind of error leaves the window open |
| L4 | **Reload and errors** (3.8), also while the game is paused | **Opus** | Change a text and a speed while playing; break the script; repair it | The score survives a reload; a broken save keeps the old script running; 100 reloads do not grow memory; one console line for each error |
| L5 | **Play and Stop in `arngine`**, with undo and menus kept; Stop, or an edit, begins the game anew; the licence script fix of section 2 | **Opus** | New project, zone, crate, script, Play, Stop, move the crate, Play | After Stop the level equals the edited one byte for byte; unsaved edits survive Play; `wreck-minute` needs no R after an edit |
| | *From here a release makes sense: games in Lua without Rust* | | | |
| L6 | **Scripts in the editor**: browser folder, New script, text editor setting, click on a console line, type file, "New project" with a small running game | Sonnet | Make a project and a script without leaving the editor except to type | Nothing is overwritten; a missing text editor is a clear message; completion works in VS Code with the Luau extension |
| L7 | **Scripts on objects and zones**: level field, version 4, instances, spawned objects with a script | **Opus** | Put a door script into a level file, play | Old levels are written byte for byte as before; a missing file keeps its entry; the order of 3.5 by test; 100 instances measured |
| L8 | **Inspector for scripts**: choose the file, edit values, undo, copy and paste | Sonnet | Two doors, one script, different heights | One undo step per change; values survive a changed script; a value of the wrong type falls back to the default with a warning |
| L9 | **Cars in Lua**: `Module::calls`, rows of `cars`, `"modules": ["cars"]` in the project; the obstacle course once more, as a Lua project | Sonnet | Drive the Lua course | Its demo run has the same hash as the Rust course; a project without cars loads none; `boundary.rs` holds |
| L10 | **Rust with Lua** (3.9) and **the state of scripts in the hash**; the rules of `wreck-minute` as an optional script | Sonnet | Change the 30 s of Wreck minute in its script while it runs | Windows and Linux CI give the same recorded hash for a script that uses every math function; an error of a Rust function shows the Lua line |
| L11 | **Export**: a folder with the program, the project and the licences; first page "Your first game in Lua" | Sonnet | Send the folder to another PC and play | Runs without the repository; the editor does not open in it; nothing outside the chosen folder is written |

L4 needs L3, L5 needs L4; L7 and L8 need L5. L9, L10 and L11 can change places. L3 or L5 may turn out to need two sessions.

## 5. Options that were weighed

| Question | Chosen | Refused, and why |
|---|---|---|
| A second API that is nicer for Lua? | The same names, one list | Objects with methods (`crate:remove()`) read better, but every call would exist and be explained twice |
| `ui` in every frame, as in Rust? | In every step, drawn from a list | In a script nothing stops `ui` from changing values, so a run would depend on the screen's speed. Price: texts are up to one step old |
| On an error: stop the game? | Stop that script only | A paused game hides what else is wrong; calling the script again floods the console |
| Reload: restart the level? | Keep `self.state` | A restart after each save makes tuning slow; R still does it |
| Limit by counted steps or by time? | Time, from a watchdog | Counting slows every loop of every script |

## 6. Not verified

- Nothing was compiled or run. Build time, program size, call cost, `/MT` with the packaged build and the CI images are open; L1 and L5 answer them.
- That table order and results repeat in Luau is from reading its hash, table and math code, not from a test.
- That `set_disabled_builtins` also stops constant folding of the math functions: read in the compiler, not tried.
- `omnilua`: facts from its crate and README; the quality of its code was not judged.
- `mlua` moves fast (Luau releases about every two weeks to a month). Its version should be pinned and raised on purpose only, as a new Luau may change results.
- Completion in VS Code with our type file was not tried. The time from proposal to L5 is not estimated.

## 7. Decisions for the owner

| # | Question | Recommendation |
|---|---|---|
| 1 | **Which Lua?** Luau is nearly the usual Lua, but not in every detail; Lua 5.4 is the one in books | Luau: the same run gives the same result, and a stuck script can always be stopped |
| 2 | **May we add the crate `mlua` 0.12.3** (with four more packages, one of them Luau's C++ code), **and use `libm` directly?** Building the engine with scripts then compiles C++ and takes longer; players notice nothing | Yes, with L1 as a trial that stops if the build becomes much slower |
| 3 | A new part of the project, `crates/script`, so that the engine itself stays without Lua? | Yes |
| 4 | Script files end in `.luau`, not `.lua`? Text editors then do not mark correct code as wrong, and Windows does not start them by accident | Yes, with a hint in the console if a `.lua` file is found |
| 5 | Shall `arngine.exe` contain the cars, switched on only by projects that ask for them? The engine itself still knows no cars; the program gets larger | Yes, at L9; else cars cannot be used from Lua without Rust |
| 6 | When a script has an error: only this script stops and the game goes on, or the whole game pauses? | Only the script stops |
| 7 | **Lua now, or camera and mouse for games first?** The older plan put Lua last, because the list of calls was still changing. Now the list makes new calls cheap to add, but without a camera and mouse Lua games are simple | L1 to L5 first, then camera and mouse (G5), then L6 onwards |
| 8 | Do projects of other people run their scripts without a question? | Yes; the scripts cannot reach files or the internet. The README says that this is no full guarantee |

L1 does not start without an answer to 1 and 2. L2 has no Lua in it and could go first. For the others the recommendation would be followed, but 5 is asked again before L9.

## 8. Result of L1 (2026-12-25)

Measured on the reference PC, release build, `cargo run --release -p script --example cost`:

| What | Cost |
|---|---|
| Empty call from a script into the engine (limit: 2 microseconds) | 0.16 |
| `game.pose` with position and rotation as two tables | 1.2 |
| The same with one vector as its result | 0.32 |
| Lending the engine for a step | 0.7 |
| 100 empty handlers in a step | 47 |
| 100 ticks with 2 calls each (goal: under 1000) | 234 |
| A new machine; loading a file of 25 lines | 459; 252 |

All in microseconds. A clean release build of the workspace takes 433 s with `crates/script` and 358 s without it: 76 s more (limit: 120 s). The added crates alone take 65 s, nearly all of it for the C++. A program that uses scripts is 1.7 MB larger; the others do not change.

**What this plan had wrong or did not see:**

- `set_disabled_builtins` is forgotten by Luau in a file with a global variable of the same name (`sin = 1` brings the platform's `math.sin` back). `math` as a mutable global has no such hole; `math.floor` then takes 33 ns instead of 12.
- Without optimization Luau's C++ needs up to 1.9 MB of stack before it stops a recursion, so a debug build would end with a crash. The workspace now optimizes `mlua-sys` in the dev profile. A project outside of this workspace needs the same lines.
- Luau's **compiler** needs up to 2 MB for text that is nested as deeply as it allows, in release too. It runs on a thread with a stack of its own.
- A memory error has no line in `mlua`, and Luau clears no garbage when it runs into the limit. The machine finds the line itself, and clears all garbage when it gets tight, so that no script fails because of what another has left.
- Errors that a Rust function returns reach `pcall` as an object with the engine's own calls in it. Here they are ordinary texts with the line of the script.
- `mlua` guards each write to a table while there is a limit: results of the engine are built outside of it, else `game.pose` costs 2.7 microseconds. For L2: vectors and several results are much cheaper than tables.

**For the next steps:**

- **A gap in the time limit:** a plain search (`string.find(text, wanted, 1, true)`, `string.split`) has no point where it can be stopped. A plain search in 1.6 MB of text, made for it, took 115 s. No honest script does this, a hostile one could freeze the program until it is closed.
- A call that waits for the disk (`spawn`, `sound`) counts as time of the script. L2 or L3 has to decide this, or a slow disk stops a script that has done nothing wrong.
- A script that was stopped for its memory has to be dropped: what it still holds is missing for the others.
- `tostring` of a table or function shows an address, which differs from run to run. The reference should say so.
- Ids are printed as `userdata: 0x...`; a name for each sort would help authors.

## 9. Result of L2 (2026-12-25)

The list is `crates/engine/src/game/calls.rs`, public as `engine::calls`. `crates/script` makes `docs/SCRIPT_API.md` from it (`script::reference`).

**Where it differs from 3.2 and 3.8:**

- A row says of each argument what holds when it is left out, and there are optional results (`Kind::Maybe`). Several results are `CallValue::Several`, beside `List` (one table).
- Two more kinds of row: `Run::Panel` (`ui.panel`) and `Run::Show` (what is in one). A `Show` row gives a `Shown`, the plain item that is kept from the step to the frames (3.4) and draws itself with the method of `Panel`.
- An id is its sort and number (`CallValue::Id`), as `script::Value` has it.
- A rotation is a vector of yaw, pitch and roll in degrees, as the editor's. `pose` gives position and rotation; `place` keeps the rotation that is left out.
- `Tick::sound` returns an error for a path outside `assets/sounds` or a file that is no `.wav`; a missing or broken file is silent, as with `Setup::sound`. Each file is read once in a run of the program.
- `Tick::random` starts from the same seed at every start of a level and is in no hash.
- Without a row, beyond those of 3.2: `level` (`Setup`), `sound_loop` and `set_loop`, as a script has no moment before anything runs. Scripts have no loops of sound until a call like `Tick::sound_loop` is wanted.
- `Module::calls` is left to L9, when there is a module with rows.

**For L3:**

- **Waiting for the disk:** `Call::waits` marks `spawn`, `sound` and `write_save`. The script's clock has to stand while such a row runs; a slow disk then stops no script.
- `start_timer` takes the seconds only, as the method does. The name of 3.4 is the script's side: L3 adds it to the arguments and keeps which timer has which.
- `script::Value` needs several results, and its `Sort` should become `calls::Sort` (`Loop` has no use).
- `vector` results of `pose` and `velocity` are new values in each call; nothing is cached.

## 10. Result of L3 (2026-12-25)

`ScriptGame` is `crates/script/src/game.rs`, its handlers are `handlers.rs`, `--play` is `crates/arngine/src/play.rs`. The sample is `examples/goal`: a crate that is driven by pushes shoves others into a zone.

**Where it differs from the plan:**

- The events of a step wait for its `tick`, which comes right after them. So the engine is lent once in a step, and the one second is for all handlers of the step together.
- `ui` runs after `start` and `paused_tick` too, or there would be a frame without panels after a restart. The engine's pause menu is always the one that is shown.
- `timer` gets the name and the id. A timer that an earlier handler of the same step has stopped does not report; in Rust its event still comes.
- `module_event(name, object, other, part, position, amount)` instead of one table, so `CallValue` has no named fields, as section 3.2 wanted.
- A warning about an unknown handler comes only for a name that is close to one (`on_tik`, `zone_enterd`), because a script may have functions of its own in its table.
- `script::Value` is gone: the machine takes and gives `engine::calls::CallValue`. The hand-made functions of L1 (`examples/shared/trial*.rs`) are gone too.
- A missing `main.luau` or first level is shown in the window like an error of the script. A broken `project.json` and a key that does not exist end the program with a message before there is a window.

**Limits beyond 3.7**, for what a script can leave with the engine: 1000 timers, 500 things on the screen, 1000 bytes for a text there, 500 letters for a printed line. Waiting for the disk (`Call::waits`) does not count as time of the script, but only up to 20 s in a step.

**Costs with the real list** (`cargo run --release -p script --example cost`, one run on the reference PC): an empty call 0.25 us (0.16 in L1), `game.time` 0.27 us, `game.pose` with its two vectors 0.70 us, lending 0.80 us, 100 ticks with two calls each 0.24 ms, a new machine with all calls 0.60 ms and loading a file of 25 lines 0.30 ms; the last two happen at each start of a level.

**For L4 and later:**

- The file is read once, when the game starts. R begins the same text again.
- `require` (3.5) and the warning when scripts take over 4 ms in a step (3.11) have no step in the table. Both came with L4.
- `arngine` now contains Luau, and `tools/third-party-licenses.ps1` still misses its licence (section 2). **No release before that is fixed in L5.**
- The saved progress is in a folder with the name of the project, so two projects of one name share it.

## 11. Result of L4 (2026-12-26)

In the engine, for games in Rust too: `Program::watch(folder)` and `Game::files_changed` (`hot_reload::FolderWatcher`; a folder that is made later or again is noticed). In `crates/script`: `files.rs` (the texts, read once and compared after a save), `memory.rs` (copies `self.state`), the reload itself in `game.rs`, `require` in `machine.rs` and `engine.luau`.

**What happens on a save** (120 ms after the last change, between two steps, also in the pause; while the F1 editor is open it waits):

| The script that was running | The saved file | Result |
|---|---|---|
| runs | loads | a new machine with the old `self.state`; `start` is not called |
| runs | does not load | the old script goes on, one console line and a panel; R restarts the old script |
| has stopped | loads | goes on with its state as it was at the error |
| has stopped | does not load | stays stopped; the panel shows the newer mistake |
| never finished `start` | loads | the level begins again, and a paused game stays paused |

**Where it differs from 3.8 or adds to it:**

- "The first run of the new file" is the loading. A mistake that shows only later, such as a wrong name in `tick`, stops the script; the next save repairs it, and the state is kept. So a stopped script's machine is kept until then.
- Timers that end while the script is stopped, and since 2026-12-26 clips that play once (`animation_done`), are told to it when it goes on, or a chain of timers would be cut for ever. All other events of that time are lost.
- If the state does not fit into the new machine (the memory is full, or over 100,000 tables), the level begins again. Otherwise a script stopped for its memory could never be repaired without a restart.
- The new file's own `Main.state = {...}` fills what the old state does not have. A value that the script had set to `nil` comes back that way.
- A table keeps its contents without its metatable; tables in two places stay one table. Keys that are tables or functions are dropped. What is dropped is told by name in one warning.
- The same text saved again does nothing, except for a stopped script, which is tried again: it may have lacked another file.
- The game compares texts, so how an editor saves (in several goes, or by renaming) does not matter.

**Placed here although no step named them:**

- **`require`** (3.5), because a reload has to know all files. It works only while files are loaded; a file runs once in a machine; a name has to be written in exactly the letters of the file, as Linux tells them apart. No path with `..`, no whole path, no link out of `scripts`.
- **The warning at 4 ms** (3.11). It is about the mean of 60 steps and not about one, or every hiccup of the computer would be told. Waiting for the disk is not in it.

**For L5 and later:**

- The console and the panel are what a person sees. In `arngine`'s editor a mistake should be shown while the editor is open; today the file waits until F1 closes it.
- `project.json` (keys, first level) is still read only at the start.
- For L7: `Machine::load_with` shares the required files among the scripts of one machine, and `carry` copies one script's state at a time; tables that two scripts share would become two.
- Recorded and network runs do not exist for scripts yet. They must not call `Program::watch`.

## 12. Result of L5 (2026-12-26)

`game/host.rs` in the engine: `module::game::in_editor` makes an editor that plays a game, `EditorGame` gives it the game. `crates/arngine/src/play.rs` gives it the script of the project. The engine knows no Lua, and a game in Rust can be given in the same way.

**How it works.** Play keeps the layout, the zones, the sun, the camera and the state of the file beside the scene, and begins a new game on the level that is there. Stop drops the game, puts all that back with the same ids and makes a new world of it. The editor with its selection and history is not touched in between, so undo goes on where it was.

**Options that were weighed:** a second program for each Play (two windows, and an unsaved level would have to go through a file); a hook for a game inside the editor's scene (the pause, input, panels and saved progress of `GameApp` a second time). Chosen: `GameApp` holds the editor, as it did behind F1 already.

| What | How it is now |
|---|---|
| Play, Enter, E and F1 in the editor of a project with `scripts/main.luau` | begin the game, always anew; `project.json` is read again, so changed keys count |
| The Stop button, F1, "Quit" in the pause menu, `game.quit()` | stop the game; the program stays open |
| A project without scripts, and `arngine` without a project | as before: the level runs without rules, E comes back |
| `scripts` without `main.luau` | an error in the status bar; Play does not begin |
| A mistake in the script | the game begins and shows it in its panel, as `--play` does |
| A script that is saved while the editor is open | loaded once to look for mistakes; the status bar tells the result. During Play it is taken over (section 11) |
| F1 in `--play` and in games in Rust | begins the game anew if the level was changed, and goes on where it was if not. A saved script is taken over while the editor is open, and the status bar shows what the script says about it |

**Where it differs from the plan or adds to it:**

- Play begins the level on the screen, not `start_level`.
- The progress that a script saves with `game.save` is kept after Stop, in the same place as that of `--play`.
- A game with modules (cars) cannot be played this way yet; it is an error that says so. L9 needs it.

**Licences.** The script takes build dependencies too and marks them: 13 more, among them `luau0-src` with the notices of Roblox and Lua.org. It stops if those are missing while `mlua-sys` is in the list. Before this step it did not run at all, because `mlua-sys` has no licence file; now it takes that of `mlua`, from the same repository.

**The packaged build** (`tools/package.ps1`, static C runtime) compiles with Luau, plays `examples/goal` and asks for no runtime DLL of Visual C++. That was open in section 6.

**For later steps:**

- L7: a zone or an object that gets a script of its own has to be in what Stop brings back (`scene/app/play.rs`).
- The editor does not warn about unsaved changes when its window is closed, during Play or not. That was so before.
