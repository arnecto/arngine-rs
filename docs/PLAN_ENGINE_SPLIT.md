# Plan: separate the engine from the game

Status: written 2026-12-23 from `main` at `41dcd57`, updated the same day for `b98c642` (optimization and physics steps 0 to 3 merged; the library's wheel model is gone). The owner approved starting the split; steps 1 to 9 are done (of 7a only the car list), step 10 is postponed until the editor is ready (owner, 2026-12-23), the rest and the decisions of section 7 marked neither done nor decided are open. Line numbers in section 2 are those of `41dcd57`.

Priority (owner, 2026-12-23): **the engine first.** Car and deformation work is paused, and the game starts once the engine is usable for games.

Goal: a game is written without touching the engine, and other people can use the engine for their own games. Games are written in Rust, later also in Lua (decision on branch `docs/languages`, commit `6f57211`); Lua itself is out of scope.

"Ready for games" means: the split; the game reacts to events (car entered a zone, part detached, time ran out); the game draws its own UI; it changes levels and saves progress; a small example game uses only the public API.

## 1. Summary

- The crate move is the easy part. Today the engine has **no generic world, no generic renderer for a game's objects and no generic editor**: all three are the car scene. They have to be made before anything can move.
- About 20,000 of the engine's roughly 36,000 lines (tests included, an estimate from module sizes) are car code. Audio, assets, textures, GPU setup, fly and orbit cameras, sun, shadow math, statistics, UI layer and editor widgets are already car-free or nearly so.
- Order: untangle inside the one `engine` crate (steps 1 to 6), then move files (step 7), then add what games need (steps 8 to 11). Each step leaves `slice --car` working.
- The two risks are the physics world (step 4, pinned hashes) and the renderer (step 5, identical pictures).

## 2. Where the engine knows about cars

Paths are those of `41dcd57`, under `crates/engine/src/` unless noted; the car files are in `crates/cars/src/` since step 7.

| Place | What it knows | What has to happen |
|---|---|---|
| `window.rs:163` `enum Scene { Slice, Car }` | The only two programs the window can run | An application trait |
| `window.rs:117-161`, `464` | `HeldKeys` produces `CarInput`; Tab cycles the driven car; R, Enter, Backspace | Input actions bound by the program |
| `window.rs:223-270` | Fixed step drives `CarSim`, logs hits, rebuilds a car whose type changed | Module hooks |
| `window.rs:416-495`, `567`, `621`, `939` | Editor keys, `log_car_event`, reload of car data files, `run_car` | Move to the car module |
| `hooks.rs` | `CarHooks` receives `&CarSim` | Moved to `cars` in step 7. Open: replaced by the game trait (step 8) |
| `hot_reload.rs:18-89` | Watches `CarType` data files; one shader file name | Modules register the files they watch |
| `car.rs:613` `CarSim` | Owns the rapier world, the static boxes, the obstacles, the layout, the tick **and** the cars and debris | Done in step 4: `world::World` and the system `car/system.rs`; `CarSim` holds both |
| `car.rs:89-200`, `227` | Ground, wall, pillar, ramp as constants and a closed `ObstacleKind`; `Layout` of cars and obstacles | Done in step 4: props in `world.rs`, which takes sizes and surfaces. Step 6: levels name the kinds by the module's catalog. Step 7: the obstacle kinds are engine objects (`obstacle.rs`), and so are their names in files. Open: `Layout` is still the car scene's own |
| `car/ground.rs` | The fix for flat ground throwing bodies is generic, but sits in the car code | Done in step 4: `world/ground.rs`; the tests with cars stay |
| `car_renderer.rs` (2,668 lines) | Camera, sun, shadows, sky, ground, obstacles, debris **and** car meshes, paint, glass | Done in step 5: `render.rs` (engine) and the car layer in `car_renderer.rs`. Step 7: the layer is in `cars` |
| `car_renderer.rs:351`, `1784`, `2102` | Chase camera, uniform block with lamp colours and the shade under cars | Done in step 5: `follow_camera.rs`; a general list of ground shades; lamp colours in a buffer of the car layer. Open: which camera is shown (chase or free) is still chosen by `CarRenderer` |
| `assets/shaders/car.wgsl` | Lighting and shadows mixed with paint wear, creases, glass, contact shade | Done in step 5: `scene.wgsl` (engine) and `car.wgsl` (cars) |
| `profile.rs` | Generic timing and histograms, but its phases name car work (crumple, lattice bend, hulls) and it takes `MAX_CARS` | Done in step 7: a module says its phases (`profile::Phases`); those of the cars are in `car_profile.rs` |
| `vehicle/` (`bump_stop.rs`, `tyre.rs`, `wheels.rs`), `examples/physics_probe.rs` | The engine's own wheel and tyre model and its measurements | Done in step 7: in `cars` |
| `renderer.rs`, `sim.rs`, `physics.rs` | The sphere slice: demo content inside the engine. `sim.rs` also holds `DT`, `Accumulator`, the hash and the random generator, which are generic | Demo to `slice`; the generic items stay |
| `sun.rs:6` | Takes `LIGHT_DIRECTION` from the sphere renderer | Own constant |
| `editor.rs:44`, `130-190`, `470` | `Object::Car` or `Obstacle`, `Direction`, `Launch`, spin; `add_car`, `drive`, `set_car_type`; undo stores `Layout`; works on `CarSim` | Done in step 6: `editor::Editor` works on any `editor::EditScene`; the car scene is one in `car_editor.rs`, with the launch keys |
| `editor/gizmo.rs` | Takes `CarSim`; full rotation rings only for cars | Done in step 6: the kind says it (`object::Turns`) |
| `editor_ui/toolbar.rs`, `outliner.rs`, `inspector.rs`, `status.rs`, `gizmo.rs` | Add menu with Sedan and Crossover, CARS / OBSTACLES groups, Vehicle, Launch and Car data sections | Done in step 6: drawn from the module's `object::Catalog` (`car_objects.rs`) |
| `scene_file.rs` | The format is cars, driven car, obstacle kinds, sun | Done in step 6: `level.rs` (version 3) and `level/files.rs`; `scene_file.rs` keeps the car scene's types and reads versions 1 and 2 |
| `debris.rs:8`, `lattice.rs:17`, `vehicle.rs:12` | Take `GRAVITY`, `Pose`, `CAR_REST_HEIGHT` from `car.rs` | Generic ones to an engine module |
| `assets.rs:18`, `scene_file.rs:770`, `editor_settings.rs:80` | Folders are found by searching upwards for `assets` from the executable | The game states its asset and data folders |
| `orbit_camera.rs`, `render.rs` | Distances and heights sized for a car, so is the half width of the sharp shadow map (4.5 m) | Settings of the follow camera and of the scene renderer, when something else is followed |
| `crates/slice/src/sound_binding.rs` | Already outside the engine; it is game code | Moves to the game |

`audio.rs` and `stats.rs` have no car references.

## 3. Target layout

```
crates/engine      world, physics, renderer, shadows, audio, assets, input, UI, editor base, levels, saves
crates/cars        suspension, deformation, parts, debris, glass, paint, car data, car renderer layer, car editor section,
                   the car scene as a program (car_app.rs)
crates/game        the owner's game: concrete cars, levels, rules, menus, sounds
crates/slice       the experiment's binary: sphere slice (spec 3.1 to 3.11) and the car sandbox, flags unchanged
examples/wreck-minute   example game using only the public API
```

Dependencies go one way: `engine` <- `cars` <- games. Cargo enforces it since step 7; a unit test of the engine (`boundary.rs`) also fails if its code or its manifest has a word for a car.

- `engine` has no knowledge of cars, and no `rapier`, `wgpu`, `winit` or `hecs` type in what a game sees. Module authors get a lower-level `engine::module` API that may expose `rapier` and `wgpu`; it is versioned with the engine and makes no promise to games. The root of the crate is empty until step 8: that is the place of the game API, so what a game uses and what only a module may use never share a path.
- `cars` is optional: a game without cars does not depend on it.
- All assets stay in `assets/`, found at run time as before. Who owns what:

| Files | Owner |
|---|---|
| `assets/shaders/scene.wgsl` | `engine` (the only asset it needs by name) |
| `assets/shaders/car.wgsl`, `assets/models/*`, `assets/cars/*.json` | `cars` |
| `scenes/*.json` | `cars` (owner, 2026-12-23): the car scene's levels and the recorded hashes. A game has its own later. The folder name `scenes` is still the engine's default for levels (`level::DIR_NAME`) |
| `assets/shaders/mesh.wgsl`, `assets/meshes/*` | `slice` (sphere demo) |
| `assets/sounds/*` | the program that plays them: `slice` today (`sound_binding.rs`), the game from step 10 on |
| `editor_settings.json` next to `assets` | `engine` (editor panels) |

### What a module plugs into

| Plug | Used by cars for |
|---|---|
| Simulation system (`world::System`): `before_step`, `contact_hooks`, `after_step`, `hash` | The phases of `CarSim::step` (A, B, C per pair, D, debris) stay inside one system, in today's order |
| Render layer: shadow, opaque, transparent passes, own shader file | Bodies, paint, cracks, windows |
| Object kinds: spawn from level data, pose, bounds, rotation axes, editor section | `cars.car` |
| Watched files | Car data hot reload |
| Events | Impact, pane broke, part off, wheel bent, engine damaged (one channel instead of today's `step_events`, `take_event`, `take_hit_report`) |

### Determinism rules for the public API (needed for LAN lockstep and later Lua)

- Game logic that touches the simulation runs in `tick` only. It gets no wall clock and no frame time.
- Random numbers come from the engine's seeded generator; math functions from `engine::math` (the `libm` implementations, not `std`).
- Events come in a fixed order. Objects are named by plain ids, never iterated from a hash map.
- Input reaches the game as per-player actions (the input stream of `PLAN_NETWORK.md`), never as key codes in `tick`.
- A game may add its own state to the state hash.
- `ui` and `frame` may only read the simulation; the signatures enforce it (`&`, not `&mut`).

### Shaped so that Lua stays easy

Ids are small copyable numbers, names are strings, values are plain numbers and vectors. Calls take and return owned values, with no lifetimes or generics in the game-facing API. Commands and queries are methods on a context. A script binding is then one function per method.

## 4. Sketch of the example game

"Wreck as much as you can in one minute." Names are proposals.

```rust
use cars::{CarCommands, CarEvent, Cars};
use engine::prelude::*;

#[derive(Default)]
struct WreckMinute {
    player: ObjectId,
    time: Timer,
    score: u32,
    best: u32,
}

impl Game for WreckMinute {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("levels/yard.json")?; // walls, parked cars, a zone named "ramp"
        self.player = cx.object("player")?;
        self.best = cx.save().get("best").unwrap_or(0);
        self.time = cx.timer(60.0);
        cx.camera().follow(self.player);
        Ok(())
    }

    // Fixed step: everything here is deterministic.
    fn tick(&mut self, cx: &mut Tick) {
        let pad = cx.input(PlayerId::FIRST);
        cx.cars().drive(self.player, pad.axis("steer"), pad.axis("gas"), pad.down("handbrake"));

        for event in cx.events() {
            match event {
                Event::Module(e) => match CarEvent::from(e) {
                    Some(CarEvent::Impact { car, speed, .. }) if car == self.player => {
                        self.score += (speed * 10.0) as u32;
                    }
                    Some(CarEvent::PartOff { .. }) => self.score += 50,
                    _ => {}
                },
                Event::ZoneEntered { zone, object } if zone == "ramp" && object == self.player => {
                    self.score += 100;
                }
                Event::TimerDone(t) if t == self.time => {
                    self.best = self.best.max(self.score);
                    cx.save_set("best", self.best);
                    cx.pause(true);
                }
                _ => {}
            }
        }
    }

    // Every frame: reads the simulation, draws, never changes it.
    fn ui(&mut self, cx: &mut Ui) {
        cx.label(Corner::TopLeft, format_args!("{:.0} s", cx.time_left(self.time)));
        cx.label(Corner::TopRight, format_args!("{}  best {}", self.score, self.best));
        if cx.paused() && cx.button("Again") {
            cx.restart_level();
        }
    }
}

fn main() -> Result<(), engine::Error> {
    engine::App::new("Wreck minute")
        .assets("assets")
        .module(Cars::new())
        .run(WreckMinute::default())
}
```

`restart_level` and `pause` asked from `ui` are queued and applied before the next tick.

## 5. Steps

Sizes: S under half a session, M one session, L two or more. One subsystem per session; Sonnet coder agents implement, the main session reviews and checks.

Checks of **every** step: `cargo fmt --check`, clippy `-D warnings`, `cargo test --workspace`, CI green on both systems when pushed, `slice --car --frames 120` exits 0, resize and close by hand. "Hashes" below means all recorded headless hashes (sphere, `--physics`, both car types, every file in `scenes/`) unchanged.

| # | Step | Size | Risk | Extra acceptance |
|---|---|---|---|---|
| 0 | Settle open branches (decision 1): done for optimization and physics | S | low | `main` holds what will be kept |
| 1 | Safety net: tests lock the hashes of **all** scene files (a new scene without a value fails); a permanent developer flag saves a picture at tick N | S | low | Test fails if any hash changes; two runs give the same picture |
| 2 | Untangle leaves: `Pose`, `GRAVITY`, `DT`, hash, random generator, light direction to engine-side modules; sphere demo (`sim`, `physics`, `renderer`) to `slice`, with a minimal trait (`window::Program`) through which the window runs it (the full application trait stays step 3); boundary test | M | low | Hashes; sphere slice flags work as before |
| 3 | Application trait: `window.rs` runs any program; car keys, logging, reload and editor keys move to a car app; input actions; the game states its folders | L | medium | Hashes; every key in the usage text still works; frame time within run-to-run spread |
| 4 | **Done.** World: the engine owns the rapier world, static props, ground fix, step, hook chain, object ids, events; cars become a simulation system | L | **high** | Hashes, with bodies added in today's order (ground, props, cars) |
| 5 | **Done.** Renderer: scene renderer with render layers; `car.wgsl` split into engine and car files | L | **high** | Pictures of step 1 identical pixel for pixel; shader hot reload of both files; frame time |
| 6 | **Done.** Levels and editor base: level format with typed objects and named zones; editor, gizmo and panels over object kinds and module sections | L | medium | Old scene files load and give the same hashes; save and load round trip; editor tests pass |
| 7 | **Done.** Move: `git mv` into `crates/cars`; engine public API reduced to what is meant | M | low | Hashes and pictures; `cargo tree -p engine` shows no `cars`; a pure move in its own commit |
| 7a | Tunables in data files: a game changes without rewriting the engine (below) | L | medium | Hashes and pictures with default files; a broken file never panics; fingerprint of the simulation data |
| 8 | **Done.** Game API: `Game`, events (zones, timers, module events), camera follow, audio access | M | medium | Headless test: a small game in a test counts a zone entry and a part off, same result twice |
| 9 | **Done.** UI screens (the small wrapper is done in step 8), level change, restart, saved progress (written atomically; a broken save never panics) | M | low | Tests for broken and missing saves; a level change frees the old world |
| 10 | **Postponed** until the editor is ready; the example is then built in the editor. `examples/wreck-minute`; `crates/game` with `sound_binding` | M | low | The example imports only `engine` and `cars`; CI builds it |
| 11 | For other users: licence, rustdoc on public items, a "first game" page | S | low | `cargo doc` without warnings; a fresh clone builds the example by the page |

Expected friction (borrow checker, metric 7): the game context must lend the world and a module's state at the same time (steps 4 and 8). The plan is separate fields lent separately, not one shared object.

Done in step 3:

- `engine::app::App` (module-author level; it may use `wgpu`, `winit` and `egui` types) replaces `window::Program` and `enum Scene`; `window::run` takes a `Box<dyn App>`. `engine::input` has the held keys and named actions; `assets::Folders` is what a program says about its folders; a program lists its watched files (`hot_reload::WatchList`).
- `car_app.rs` is the car scene. `hooks::CarHooks` is unchanged.
- `app`, `input`, `window`, `hot_reload` and `ui_layer` are on the boundary test's list. `profile.rs` stays off: it sizes the rebuild times by `car::MAX_CARS` and its phases name car work. The window therefore returns a program's measurements as `Any` (`car_app::CarMeasurements`); step 4 or 7, where modules register their phases, can give them a type. `hooks.rs` is car code.
- Not moved: `examples/physics_probe.rs` still searches for `assets` itself.

Done in step 4:

- `engine::world` (module-author level; it shows `rapier` types): `World` has the physics world, the ground and the props with their ids, the ids of all objects (`ObjectId`, one row of numbers for props and cars), the step count and the ground fix. `World::step` runs a `System`: `before_step`, the physics with the ground fix and then the system's hooks, `after_step`. The world switches hooks on for the ground only.
- World, system and events are fields side by side in whoever runs them (`CarSim`), so that the world can be lent to the system. No borrow-checker redesign was needed.
- `CarSim` stays as the front of the car scene for the renderer, editor, scene files, `CarHooks` and the headless run; it also keeps the layout, the assets per car type and the profile.
- Events: `Events<E>` is the channel, typed by the system and cleared by the world at each step; `CarSim::step_events` reads it. `take_event` and `take_hit_report` (the log) are not in it: they live longer than a step and come car by car, so moving them would reorder the log. One channel for a game is step 8, as are events of the engine itself and of several modules.
- One system per step. Several modules need a system made of systems, or a list (`World::step` takes trait objects), and an event type that holds theirs.

Done in step 5:

- `engine::render` (module-author level; it shows `wgpu` types): `SceneRenderer` owns the device, the uniform block, both shadow maps, the sun, the pipelines and meshes of the props and the sky. `render` takes the frame, a `SceneView` (eye, target, the point the shadow maps follow, `World::props()`, the selected prop), the layers and the UI.
- A module draws as a `RenderLayer`: `ground_shades` adds to the list of soft shades, `draw` is called in the stages `Shadow(Near)`, `Shadow(Far)`, `Opaque` and `Transparent`. The order of the main pass is props, every layer's opaque things, sky, every layer's transparent things. Bind groups 0 and 1 are the engine's; those of a layer begin at 2. Renderer and layers are held side by side, like world and system; whoever holds them brings a layer up to date before `render`, so the layer trait needs no generic state.
- The cars' layer keeps today's order inside its stages: per pipeline every car, then debris; windows last. Debris and sparks stay with it (owner's decision).
- A prop's colour and checker are its `PropLook`, given with its `PropSpec` and kept in the world, never read by a step or covered by a hash. Only a prop with a checker shows the ground shades, as before. Props are drawn with one box mesh per size, in the order of `prepare_props`; the instance buffer grows with the number of props, so there is no limit on them in the renderer.
- Shaders: `scene.wgsl` alone makes the engine's pipelines; `scene.wgsl` with `car.wgsl` joined after it makes the cars'. `shader::ShaderSource` joins the text and finds the file and line of an error again. A reload replaces all pipelines or none.
- Two values of the lighting (the finish of matte surfaces, and the full sky light of what nothing shades) are in the uniform block although they never change. As constants of the shader they gave other last bits: one to four pixels of a picture were off by one step in 7 of the 10 recorded pictures. The next one who tidies the shader must compare pictures.
- `DrawCount` is in `stats.rs`. `CarRenderer` still holds the cameras, the editor's view and the measurements, whose phases name car work (`profile.rs`, step 7).

Done in step 6:

- `engine::object`: a module describes what it brings as data, a static `Catalog`: groups (heading, icon, how many at least and at most), kinds (name in files, how it turns, bounds, sections of properties), the entries of the Add menu, a reader of older files. Properties are a choice, a whole number, three whole numbers, or a mark that exactly one object has. A new type of property is a new `PropertyKind`, one arm in the level format and one in the inspector.
- `engine::level`, format version 3: `objects` (kind, number, position, rotation, `properties`), `zones` (name, box, position, rotation), `sun`. Every property is written, so a later change of a default changes no level. Unknown fields of a known kind are errors. Objects of an unknown kind are kept as they are, written again after the known ones and reported. A colour of a prop can come as an optional field next to `properties` without a new version for old files; a build from before it would refuse the new ones.
- Versions 1 and 2 are read by the module that wrote them (`Catalog::older`), and what they say goes through the same checks as version 3. The files in `scenes/` are unchanged; saving one in the editor writes version 3.
- Zones and unknown objects are held by the world (`World::passive`), not by a module: a reset, undo, the unsaved mark and saving cover them for every module, and step 8 finds them there. No step reads them and no hash covers them. The editor lists zones when a level has some, and moves, turns and deletes them. **Not there:** adding, naming, resizing, drawing and picking them (C1 of `PLAN_EDITOR_FULL.md`); a level file is the only way to make one.
- `engine::editor`: `Editor<S: EditScene>`. The scene keeps its own layout type, which undo copies; the engine sees objects as `ObjectView`. The selection is a list, with at most one object for now. Property changes go by name through `EditScene::set_value`, so undo and limits are written once. Generic, not `dyn`: the layout is a type of the scene, and nothing has to choose a scene at run time.
- `editor_ui` draws the object list, the Add menu and the inspector from the catalog. The tests of editor and panels run on a small scene without cars (`editor/toy.rs`).
- `editor`, `editor_ui`, `level`, `object`, `placement` and `zone` are on the boundary test's list.
- Still car code: which editor key does what and the shortcuts (`car_app.rs`; in the engine since step 7), the picking of the free camera (`CarRenderer`), the start of a scene file (`SceneData::start`). `engine::object` and `editor` serve one module per scene; several need a catalog made of theirs, like the systems of step 4.

Done in step 7:

- `crates/cars` holds everything about cars, with today's file names, and the measurements (`examples/physics_probe.rs`). It depends on `engine`; `slice` depends on both. Order of the commits: obstacles, editor keys, profile, `engine::module`, the move alone, the narrower API.
- **What a module author gets** is one file, `crates/engine/src/module.rs`: the re-exports of `engine::module::{app, assets, audio, base, editor, editor_ui, fly_camera, follow_camera, gpu, hash, hot_reload, input, level, object, obstacle, orbit_camera, placement, profile, random, render, shader, shadow, stats, sun, texture, time, ui_layer, window, world, zone}`. The traits to implement are `app::App`, `world::System`, `render::RenderLayer`, `editor::EditScene`, `profile::Phases`, and the data to give is an `object::Catalog`. The engine's own modules are private. The lint `unreachable_pub` reports an item that is `pub` without being in that list.
- **Internal** are, among others, saving of pictures, file watching and its delays, the editor's gizmo handles, panels, themes and settings, the shadow projections of the scene renderer, tolerances and limits of levels, and the accumulator of the fixed step.
- `engine::obstacle`: the kinds wall, pillar, ramp and block with their sizes, looks, bounds and catalog entries. Names in level files are unchanged. Which obstacles the car scene begins with is its own.
- `engine::editor::keys`: the general editor keys and the Ctrl shortcuts for any `EditScene`; a program adds its own (the cars: Tab, T, + and -). The keys of the free camera are `fly_camera::BINDINGS`.
- `engine::profile::Profile<P: Phases>`: times by the phases of a module. `app::RunReport` still carries a program's measurements as `Any`: only the program that made them prints them.
- `shader::ShaderSource::check` checks a module's shader in a test without a GPU.
- Versions and features of crates that several members use are in the workspace's `Cargo.toml`, so `enhanced-determinism` (rapier), `libm` (glam) and `float_roundtrip` (serde_json) hold for `cars` too, also when it is built alone.
- **Open:** the layout of props is kept by each scene, so another program with obstacles repeats what `car.rs` does for them (done in step 8); picking and the choice of the camera are still in `CarRenderer`; the public side of `cars` was not reduced (`slice` and the example use 12 of its modules; some items are used by its own tests only); `sound_binding.rs` stays in `slice` until step 10.

Done in step 8 (the sketch in section 4 is older; this is what there is):

- **Two levels, two places.** The root of `engine` is the game API: `Game`, `Setup`, `Tick`, `Ui`, `Panel`, `Place`, `Event`, `ModuleEvent`, `TimerId`, `PlayerId`, `Program`, `Headless`, `Error`, `ObjectId`, `Pose`, `SoundId`, `LoopId`, `PlayParams`, `Vec3`, `Quat`. A boundary test keeps `egui`, `wgpu`, `winit` and `rapier` out of its declarations. What a module does for games is `engine::module::game`. A game on the cars uses `cars::game` besides the root.
- **`Game`** has `load` (once: level, sounds), `start` (the level stands at its beginning: after `load` and each time the editor has put it back), `event`, `tick` and `ui(&self)`. All of them are optional. Events come as calls, not as a list in `tick`: a list borrowed from the context would forbid every command inside the loop.
- **Events** of a step reach the game before its next `tick`: the module's in its order, then zones in the order of the level, then timers by age. They are plain data and not part of a state hash. A zone notices the origin of an object that moves (cars; not parts that came off). An object that begins inside a zone enters it in the first step. A module's event has a name with a dot (`cars.part_off`), object, other object, part, place and one amount, so a script can read it without types.
- **Input** is named actions with the names of keys (`.action("gas", &["W", "Up"])`), per player, as bits for each step. A button of the UI is an action too, so a run is given by its input alone.
- **UI wrapper:** panels at nine places, with text, title, bar and button. `module::game::raw_ui` lends the `egui::Ui`.
- **A program** is `Program::new(title).module(Cars::new()).action(..).run(game)`; `.headless(game)` runs it without window, GPU or sound; `module::game::into_app` gives the window's program to those with options.
- **Obstacles** of a level are `engine::obstacle::Obstacles` (list with ids, building, adding, moving, removing), used by `car.rs`.
- **Feature `editor`** (`engine`, `cars`, `slice`; on by default): without it the editor, its panels, settings and keys are not compiled. With it, F1 opens the editor in a game. A release game builds with `default-features = false`.
- **Cars:** `CarSim::step_inputs` takes a driver's input for each car (the first part of `PLAN_NETWORK.md`, step 1); `step` is that with one driver. The camera and the near shadow map can follow any car or obstacle.
- **Car list:** a broken list is reported and the built-in one used, which is right for one player. A shared run has to refuse; there is none, so `game::Cars` only says so. A second game in one process may install the same list again.
- **Open:** random numbers for games; a game's own state is not in `state_hash`; steering is keys only, no axis; bent wheels and engine damage are in the log but no events; `start` after the editor's R does not launch the cars that the level launches, as before; one module per game; the window has one player.

**Order after step 9** (owner, 2026-12-23): step 10 waits for the editor, in which the example game is to be built. Step 11 does not depend on it except for the "builds the example by the page" part of its acceptance.

Done early from step 10 (owner's request, 2026-12-24): `examples/wreck-minute`, a game that imports `engine` and `cars` (its `main.rs` also uses `engine::module` for `--frames` and `--shot`). It was not built in the editor; its level can be changed there. It replaces nothing in `slice`. `crates/game`, `sound_binding` and CI for the example are not done. What it found missing is listed in its `README.md`.

Done in step 9:

- **Pause.** `Tick::pause` and, in a window, Esc. A paused game gets `Game::paused_tick` instead of `event` and `tick`; nothing moves, time and timers stand, and buttons of the UI are actions there as usual. Events of the step before the pause arrive after it. `Game::pause_menu` draws the game's own menu; without one the engine shows Resume, Restart and Quit. Loops are silent while paused. In the editor (F1) Esc closes the window as before, and programs that are not games keep it (`App::escape`, `wants_exit`, `closing`).
- **Restart and level change.** `Tick::restart_level`, `change_level(name)` and `quit`. Restart and change are done after the step in which they are asked for, instead of its simulation; then `Game::start` is called and the game is not paused. Both run like a fresh load (tests compare the hashes): the cars are launched as the level says, and held commands are dropped. A restart keeps what `load` added to the level (`Stage::restart`); a change of level does not. A name that cannot be one or a missing file is an error of `change_level`; a file that cannot be loaded is reported and the old level stays.
- **Saved progress.** `save(key, value)`, `saved(key)`, `forget_saved` and `write_save` (`engine::SaveValue`: `bool`, number or text). One file per game, `<APPDATA>/arngine/<title>/save.json` (Linux: `$XDG_DATA_HOME` or `~/.local/share`, then the same): `{"version": 1, "values": {..}}`, at most 256 values, keys 64 bytes, texts 512 bytes, file 1 MiB. Written to `save.json.tmp` and renamed, when the game asks and when it pauses, restarts, changes level or ends. A file that cannot be used (broken, too large, newer version) is reported and renamed to `save.kept-<n>.json` before the first writing. A title that is no plain folder name is changed and gets its hash. A game without a window keeps its progress in memory unless `Program::saves` gives a folder.
- **Not there:** the sketch's `Corner` labels and `cx.button` returning `bool` (a button stays an action); a way for a game to see that its save was unusable; several save slots; a change of the title loses the save.

Notes on the risky steps:

- **Step 4.** Do it in two commits: first move the fields into a world struct that `CarSim` holds, then invert who calls whom. Rapier takes one hook object per step, so the engine must compose its ground fix with the module's jam hook; a body that today has no hook must keep none, because a hook turns off contact recycling and changes the last bits (spec 3.12, "Ground contacts").
- **Step 5.** Keep today's draw order: scene, then per pipeline every car, debris, sky, glass last. Do not share or merge buffers in the same step.


### Step 7a: tunables in data files (car list done; the rest is not approved yet)

Goal: change a game without rewriting the engine or recompiling it.

**What is in code and what is in files today** (checked by reading the source, 2026-12-23):

| Value | Today |
|---|---|
| Car mass, engine, brakes, steering, suspension, tyres, wheels, damage zones, part strength, driving damage, breakage, air | **Files**: `assets/cars/<type>.json`, versioned, hot reloaded |
| Car list (name, label, model and data file, body profile, panel bands, folds, side bands, bounds) | Code: `enum CarType` in `car_type.rs` and the tables it points to |
| Deformation, paint damage, lattice, crease, wheel and debris rules | Code: about 160 named constants in the simulation files (`car.rs` not counted) |
| Sound to event mapping, sound file names, gears, engine pitch, gains | Code: `slice/src/sound_binding.rs` (the `.wav` files are assets) |
| Key bindings | Code: `BINDINGS` in `cars/src/car_app.rs` and `engine/src/fly_camera.rs`; editor keys in `engine/src/editor/keys.rs` |
| Gamepad | Not supported at all |
| Camera (chase distance and height, field of view, limits, sensitivity) | Code: `orbit_camera.rs`, `fly_camera.rs`, `render.rs`, `car_renderer.rs` |
| Sun, sky, ambient light | Code: default direction in `sun.rs`, sky colours in `scene.wgsl` |
| Materials and colours (paint, glass, inner, ground, obstacles, highlight) | Code: `car_renderer.rs`, `car.wgsl`; ground in `car.rs`, obstacles in `engine/src/obstacle.rs` (`PropLook`); highlight in `render/mesh.rs` |
| UI texts | Code, English only; there are no Ukrainian texts and no translation system |

**Two groups, kept apart:**

- *Simulation data* (car parameters, car list and shapes, damage rules, ground, level contents). Every
  player must have identical values (lockstep). A state hash only shows a difference after the states
  have diverged, so loading must also give a **fingerprint of the simulation data** that players compare
  before a run, and that recorded hashes are tied to. Changing such a file during a run is a
  developer action (hot reload), never silent in a shared run.
- *Presentation data* (sounds, bindings, camera, light, sky, colours, texts). May differ between players
  and is never read by the simulation or covered by hashes.

**Rules:**

- A missing or broken file never panics: keep the built-in or last good value and report the file and the
  reason. For simulation data in a shared run, refuse to start instead of falling back.
- Each file has a `version`; values are range-checked when loaded.
- Built-in defaults equal today's values, so the recorded hashes and pictures do not change when a value
  moves to a file.
- Move a value when a game needs to change it, not all at once. Constants that describe the method
  (grid sizes, solver rounds, tolerances) stay in code.

**Order inside the step:** car list and car shapes; presentation data (bindings, sounds, camera, light and
colours); UI texts with a language choice; then the damage rules a game actually wants to tune.

**Place in the step order:** next, after step 7 and before step 8, so the game API is written against
loaded data. It can use the loading and error reporting of levels (step 6).

Since step 7 each value has an owner, and the step falls into parts that can be done apart:

- `cars`: the car list and shapes, then the damage rules (simulation data, with the fingerprint). Only the
  car list has to come before step 8, because games name cars by it.
- `engine`: one loader for versioned, checked files that keep the last good value; camera, sun and sky,
  obstacle colours, bindings of the free camera and the editor (presentation data). The program says which
  file it wants, as it does for its folders.
- The program: its own bindings, the sounds and texts. The sound table fits step 10, where
  `sound_binding.rs` moves to the game.

Size L, risk medium. Extra acceptance: hashes and pictures unchanged with the default files; tests for a
missing, broken and out-of-range file of each kind; the fingerprint changes when a simulation value does.

Not checked: whether any value of the `.glb` models affects the simulation, and how a missing sound file
is handled.

Done in step 7a, first part (the car list only; the table above shows the state before it):

- `assets/car_list.json` (version 1) with 1 to 16 cars: `name`, `label`, `model`, `data` (plain file names in `assets/models/` and `assets/cars/`) and `shape` (`sedan` or `crossover`). `cars::car_list` reads and checks it; a missing or wrong file is reported and the built-in list of the two cars is used. The shape sets (hull profile, panel bands, folds, side bands, bounds) stay Rust tables (`car_type::Shape`).
- `CarType` is a place in the list. The list is one per process, installed by the program before anything asks for a car (`car_list::install_from`; `slice` does it for `--car`), and is not read again. The editor's type choice and Add menu are made from it (`car_objects::catalog`). The engine is unchanged.
- `CarList::fingerprint` covers each car's name, model file, data file and shape, in order, not the labels, the files' contents or the shape tables. Nothing compares it yet: there is no shared run. It is not part of the state hashes. A shared run must also refuse to start instead of falling back to the built-in list.
- **Not done, not approved:** bindings, camera, light and colours, the sound table, damage constants, texts.

## 6. Other plans and branches

| Work | Overlap | Proposed order |
|---|---|---|
| `claude/engine-optimization-0cfc33` | | Merged; `profile.rs` is engine code |
| `feature/physics-steps` | | Merged with the engine's own wheels as the only model; further physics work comes after the split |
| `feature/lod-select`, `feature/lod-simplify` | New files only (`lod.rs`, `simplify.rs`) | Any time; drawing with LOD (renderer changes) after step 5 |
| `docs/PLAN_NETWORK.md` | Step 1 changes `CarSim::step`; step 5 changes `window.rs`, `editor.rs` | Its steps 1 to 4 after step 4 here, on the input actions of step 3; step 5 after step 6 |
| `docs/PLAN_EDITOR.md` | Editor files | Finish open editor work before step 6 |
| `feature/sheet-*`, `feature/body-split`, `feature/panel-cage-plan` | Car deformation, renderer, model | Owner says whether they are still live (decision 2) |

## 7. Decisions for the owner

| # | Question | Recommendation |
|---|---|---|
| 1 | Merge optimization and physics branches before the split? | **Done** (merged into `main`) |
| 2 | Are the sheet, body-split and panel-cage branches still wanted? | Merge or drop them before step 7 |
| 3 | Start now, or after more gameplay physics work? | **Decided:** split now, physics afterwards (owner, 2026-12-23) |
| 4 | Crate names | `engine` and `cars` while private; a distinctive engine name (for example `arngine`) only if published to crates.io |
| 5 | Where does the owner's game live? | In this repository until step 11, then its own repository that depends on the engine |
| 6 | Game UI: raw `egui`, or an engine wrapper? | **Decided:** a small wrapper (text, button, bar, panel), which Lua can call; raw `egui` as a Rust-only escape (owner, 2026-12-23) |
| 7 | May games see `rapier` and `wgpu` types? | **Decided:** no; only module authors (owner, 2026-12-23) |
| 8 | Level format | A new version 3 with typed objects; keep reading versions 1 and 2 |
| 9 | Is the editor part of a shipped game? | **Decided** (owner, 2026-12-23): a Cargo feature `editor`, on by default, off in a release game |
| 10 | Licence (there is no `LICENSE` file, so others may not use the code today) | `MIT OR Apache-2.0`, after checking the licences of the sounds and models |
| 11 | What happens to `slice`? | Stays as the experiment's binary with its flags and hashes, so the C++ comparison spec stays valid |
| 12 | The experiment spec calls the car scene "3.12" of one program | Keep the spec text; add one line there that the code is now split |

## 8. Not verified

- Nothing was built or run for this plan; hashes, frame times and test counts are from the documents and journal.
- Not every file was read in full. `car.rs`, `car_renderer.rs`, `editor.rs`, `scene_file.rs` and `editor_ui/` were read by outline and search; some car couplings may be missing from the table.
- The state of the unmerged branches beyond their names, commit counts and changed files.
- The licences of the assets for publishing.
- The sketch in section 4 does not compile; names and signatures will change when steps 3 to 9 are built.
- No session estimate beyond the S/M/L sizes.
