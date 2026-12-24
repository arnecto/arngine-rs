# Plan: the engine's own scene (G1) and modules that add to it (G2)

Status: **G1 is done** (2026-12-23, the seven commits of section 3; what is left to check by hand is in the journal); **G2 is done** (2026-12-24, rows 1 to 11; what is left to check by hand is in the journal). The design below was written 2026-12-23 from `8f1ca13`, before any code. G1 and G2 are the steps of `PLAN_ENGINE_GAPS.md` section 4; both are approved, the choices marked **owner** in section 5 are not. One commit below is one brief for a Sonnet coder agent.

What G2 changed for whoever uses the engine: a program takes several modules, in the order of the `.module()` calls, which is part of a run; `Module::open` gives a `SceneModule`, and `game::Stage` and `game::Opened` are gone (a module's extensions of a context reach it through `scene::module` and `scene::module_mut`); the scene owns the rules that were the car scene's (which car is driven, numbers of names, the heading of a new ramp); games can move cars with `Tick::place`; `cars::game::Cars` is no longer `Clone` or `Copy`.

## 1. Target shape

One type, `scene::Scene`, is the level that runs: it owns the world, the layout and the modules. `scene::SceneApp` is the only program around it: renderer, camera, editor, files, keys. A game runs on `SceneApp`; `slice --car` is `SceneApp` without a game.

| Thing | Owner today | Owner after G2 |
|---|---|---|
| World, ground, reset, restart count | `CarSim` | `Scene` |
| Layout (what undo copies), numbers, "only one" rule, add, copy to a level | `CarSim`, `Layout`, `car_editor.rs`, `scene_file.rs` | `Scene`, as data: `SceneObject` |
| Engine objects (obstacles now; models and lamps later) | `Layout::obstacles` in `cars` | `Scene` |
| Zones, unknown objects | `World::passive` | unchanged |
| Catalog | one static per module | `Scene`: the engine's joined with the modules' |
| Scene renderer, sun, shader reload | `CarRenderer`, `CarApp` | `SceneApp` |
| Follow, orbit and free camera, picking ray | `CarRenderer` | `ViewCamera` (engine), held by `SceneApp` |
| Editor, panels, file panel, undo stack | `CarApp` | `SceneApp` (types unchanged: `Editor<Scene>`) |
| Moving things, their hash, events, data files, meshes | `CarSim`, `CarApp`, `CarRenderer` | the module |

```rust
// Game API: a game without and with cars.
Program::new("Empty").run(Empty)                      // struct Empty; impl Game for Empty {}
Program::new("Wreck").module(Cars::new()).run(game)   // .module() again for a second one

// engine::module::scene
/// An object of the layout: `level::LevelObject` with the id it has while the program runs.
pub struct SceneObject { pub id: ObjectId, pub object: LevelObject }

pub struct Layout { own: Vec<SceneObject>, modules: Vec<Vec<SceneObject>> }  // Clone + PartialEq + Debug

/// Replaces `Stage` as what `Module::open` returns.
pub trait SceneModule: System + Any {
    // Content
    fn catalog(&self) -> &'static Catalog;                  // its own groups and kinds only
    fn start(&self) -> Option<Level> { None }               // the scene until a level is loaded
    // Layout to world. `objects` is its part of the layout, in order, within the limits.
    fn build(&mut self, world: &mut World, objects: &[SceneObject]);  // into a fresh world
    fn change(&mut self, world: &mut World, objects: &[SceneObject]); // edit, undo: what stays keeps its state
    fn put(&mut self, world: &mut World, id: ObjectId, pose: Pose);   // at rest there; the layout is not told
    fn begin(&mut self, _world: &mut World) {}              // Enter, a loaded level: the launches
    fn props_changed(&mut self) {}                          // places in `World::props` have moved
    // Questions
    fn pose(&self, world: &World, id: ObjectId) -> Option<Pose>;
    fn movers(&self, world: &World, each: &mut dyn FnMut(ObjectId, Vec3));
    fn events(&self, _each: &mut dyn FnMut(ModuleEvent)) {}
    fn subject(&self) -> Option<ObjectId> { None }          // what the camera follows by itself
    // Window (all with empty defaults; nothing above may need a renderer)
    //   create_layer(&SceneRenderer, measure), load_shader(&SceneRenderer), use_shader(),
    //   before_frame(&mut World, editing), prepare(&World, &LayerFrame) -> bool, layer() -> Option<&dyn RenderLayer>,
    //   drawn(&FrameCost), watch_list(), file_changed(&mut World, index, first_change), report() -> DataReport,
    //   bindings(), drive(&Input), scripted(tick), key(KeyCode, &KeyContext) -> Option<KeyAction>,
    //   status(editing, selected) -> String, take_measurements()
}
```

### How things are joined

- **Order of bodies (part of every hash):** ground, engine objects in layout order, then each module in the order of the `.module()` calls. That is today's ground, props, cars. Undo changes the modules first, calls `props_changed`, then changes the engine objects, as `CarSim::set_layout` does now.
- **Systems:** `Modules(Vec<Box<dyn SceneModule>>)` is itself one `System`: `before_step`, `after_step` and `hash` go through the modules in order with one hasher, so one module gives exactly the bits it gives alone. `World::step` stays as it is, but `System` loses its event type: each system keeps its own events and gives them out as `ModuleEvent` (cars keep `SimEvent` inside for sound).
- **Contact hooks:** `Modules` implements `PhysicsHooks`: `filter_contact_pair` starts from the first module's answer and intersects the others (`None` wins), `filter_intersection_pair` is "all", `modify_solver_contacts` calls each in order. It switches no hook on. A module must ignore colliders that are not its own.
- **Hash:** the modules, then those engine objects that a *game* has moved since the level began (place in the layout and pose, never the id: a reload gives new ids). With none moved nothing is written, so car hashes cannot change.
- **Catalog:** groups and Add entries of the modules first, then the engine's (today's order: CARS, OBSTACLES). Made once when the program opens and leaked (`&'static` stays; a few KB). Copied kinds and entries get their `group` index moved. The same kind name twice, or two `older` readers, is an error of `Program::run`. `objects` is joined with " or " (engine first), `keys` with ", ". Groups are told apart by address, so outside `join` only the joined catalog may be used. `Level::from_json` must look the kinds of an `older` draft up again by name, or their group index is that of the module alone.
- **Layers:** in module order; the engine's order of stages is unchanged. A shader reload builds the engine's and every module's pipelines first and uses all or none.
- **Reaching a module from a game:** `scene::module::<M>(cx)` and `module_mut` give the module and the world, in place of `stage::<CarApp>`. Extension traits such as `CarCommands` stay as games see them.

### Why the layout is data (the main decision)

| Option | For | Against |
|---|---|---|
| **A. The engine owns `Vec<SceneObject>`; a module adopts it (`build`, `change`)** | Numbering, add, undo, capture, copy (S2), object parts (G3), game kinds (C4) and Lua are written once; the editor's test scene (`editor/toy.rs`) already works so; every car property is in `Values`, nothing is lost | Cars translate the list into their typed `Layout` |
| B. Each module keeps its own layout type, cloned and compared through a trait object | Less change in `cars` | Every module repeats about 300 lines; G3 and C4 would have to undo it |
| C. `Scene<M>` generic over the modules | Static types | Tuples of modules, longer builds, nothing a data file could list |

**A.** The cost of `dyn` is a few calls per step and one more per hooked contact, which already goes through `dyn PhysicsHooks`.

## 2. What moves

| From `cars` | To | How |
|---|---|---|
| `GROUND`, `GROUND_PROP` (`car.rs:99-111`) | `scene::GROUND`, `GROUND_CENTRE` | same values to the bit; `cars` refers to them |
| `CarRenderer`: `follow`, `orbit`, `fly`, `view`, `look`, `scroll`, `centre_view`, `camera`, `look_point`, the two chase constants | `view_camera.rs` `ViewCamera` | as it is |
| `CarRenderer`: `SceneRenderer`, sun, highlight, acquire, `reload_shader` | `scene/app.rs` | rewritten once in G1, deleted in `cars` in G2 |
| `CarApp`: editor, panels, files, keys, mouse, `status`, `load`, `restart` | `scene/app.rs` | the same |
| `impl EditScene for CarSim`; next number, "only one", clamping after a type change, driven car after a removal | `scene/edit.rs`, `scene/objects.rs` | as generic rules over `Values` |
| `Added::from_index`, `add` | `object::Addition` gets `kind` and `values`, `ObjectKind` gets `stands` | data |

**Stays in `cars`:** `Car`, `CarSystem`, debris, `Layout` and `CarSpawn` (typed, for the cars' own use), kits, `CarLibrary`, `CarFiles`, `CarLayer`, statistics, driving and launch keys, status text, `CarHooks`, reading versions 1 and 2.

**`CarSim` stays as a thin front** (`World`, obstacles and the new `CarSet`) for the headless run of `slice`, `physics_probe` and about 100 tests. Replacing it would touch thousands of lines of tests for nothing. Its copy of the scene logic (reset, obstacles) is guarded by running the recorded hashes through both it and `Scene`.

**New in the engine:** `scene.rs`, `scene/{objects,edit,app,modules}.rs`, `view_camera.rs`; tests in `crates/engine/tests/game.rs`; examples `empty.rs` and `gate.rs`.

## 3. Commits

Checks of **every** commit: fmt; clippy `-D warnings` with and without `--no-default-features`; `cargo test --release --workspace`; journal entry. "Hashes" are locked by tests: `the_scripted_runs_of_every_scene_keep_their_recorded_hashes`, `scenes_saved_again_keep_their_recorded_hashes`, `a_run_with_edits_and_undo_keeps_its_recorded_hashes`, `the_physics_digest_stays_as_recorded`, `crates/cars/tests/game.rs`. No recorded value may be edited in these steps. "Pictures" are not locked by a test: build the commit before in another target folder, run `slice --car --scene <file> --screenshot <bmp> --at-tick <n>` with both and compare bytes: all 11 files in `scenes/` at ticks 1, 60, 200 and 400, and one with `--no-shadows` (ten pictures missed a pixel in split step 5). "Trace" is the posted-key script of split step 3 (window titles and log lines equal); "window" is `--frames 120` with and without `--car`, resize, minimize and close. Run builds one at a time (8 GB).

### G1

| # | Commit | Files | Must stay; check | Risk |
|---|---|---|---|---|
| 1 | **`ViewCamera`** out of `CarRenderer`. `update(subject: Option<ObjectId>, pose, time)` snaps when the subject's id changes; `CarRenderer` uses it. With no subject it looks at the given point from the default orbit | new `view_camera.rs`, `module.rs`, `car_renderer.rs` | pictures, trace, window; unit tests: snap, entering edit mode does not jump | low |
| 2 | **Catalog as data.** `Addition { label, kind: &'static str, values }` (its group comes from the kind); `ObjectKind::stands`: `FreeSpot` (faces the camera; cars), `AtPoint`, `Rising(degrees)` (ramp: along the heading of what the camera follows, today the driven car, else away from the camera); a static engine catalog in `obstacle.rs`; `World::prop(id)`. `CarSim::add` reads the new fields in place of `Added` | `object.rs`, `obstacle.rs`, `world.rs`, `editor.rs`, `editor/toy.rs`, `editor_ui/toolbar.rs`, `car_objects.rs`, `car_editor.rs` | hashes; editor tests unedited except where they name `Added`; trace | low |
| 3 | **`Scene` without a window**, engine objects only: `GROUND`, `load(&Level)`, `reset`, `add`, `remove`, `place` (layout), `put` (game: world only), `set_value`, `object(name)`, `pose`, `capture`, `restore_default`, `advance`, `state_hash`, `edits()` (a counter for the title). The start scene (only the ground) gets its ids once and keeps them. Props are changed straight from the `SceneObject` list, in the order of `Obstacles::change_to`; `Obstacles` stays for `CarSim` | new `scene.rs`, `scene/objects.rs`; `car.rs` (ground constants only) | hashes; tests: props follow add, remove, undo as in `obstacle/layout.rs`; reset gives the hash of a fresh load; two put objects hash in layout order | medium |
| 4 | **`EditScene for Scene`** | `scene/edit.rs` | tests: add, delete, undo, save and load a level with a zone; numbers and limits | low |
| 5 | **`SceneApp`**: `App` and `Stage` over `Scene`, `SceneRenderer`, `ViewCamera`, `Editor`, `LevelFiles`, `EditorUi`; keys through `editor::keys`; without `editor` R, Enter and C as `CarApp::car_key` has them. Copy the order of `CarApp::build_ui`, `after_render` and `CarRenderer::render`. The title is built again only when mode, selection or `edits()` change | `scene/app.rs`, `module.rs`, `boundary.rs` (`Scene`, `SceneApp`, `SceneModule`, `SceneObject` join `NOT_FOR_GAMES`) | tests without a window: E, R, Enter, Ctrl+Z, Backspace; nothing of `cars` changes | medium |
| 6 | **`Program::new(title)`, `.module(m)`, `Tick::place(id, pose) -> bool`**. Without a module the stage is `SceneApp`; with one it is, until G2, what the module opens; a second module is an error until G2. Movers are the engine objects that the game has moved. All callers and doc comments change | `game/{program,context,stage}.rs`, `game/tests.rs`, `scene.rs`, `crates/cars/tests/game.rs`, `car_app/stage.rs` (tests) | hashes; `crates/cars/tests/game.rs` changes in its `Program::new` lines only | low |
| 7 | **Acceptance.** `crates/engine/tests/game.rs` (public API only): loads a level, moves a wall through a zone, gets entered and left, restarts, same hash twice and after a level change. `examples/empty.rs` under 20 lines; `examples/gate.rs`, the same game in a window, with `--frames n` and `--shot <bmp> <tick>` through `into_app` | tests, examples, plans, README lines on games | two `--shot` runs equal; by hand: F1, add, drag, save, undo, Esc menu, resize, close; with `--no-default-features` too | low |

**Finding:** the acceptance asks for a zone event, but zones notice only what moves, and without a module nothing does. `Tick::place` is the smallest step of G4 that closes this; it jumps, it does not push. The other ways were a movable box (belongs to M2, high risk) or letting still objects enter zones (would change what car games hear).

Nothing of G1 is thrown away: G2 adds a list of modules to `Scene` and calls to `SceneApp`. Only the branch in `Program` for a module's own stage goes.

### G2

| # | Commit | Files | Must stay; check | Risk |
|---|---|---|---|---|
| 1 | **Several systems.** `System` without `Event`; `CarSystem` holds its `Events`, cleared at the start of `before_step`; `World::step(&mut dyn System)`; `Modules` with joined hooks, over `Box<dyn System>` until commit 4 | `world.rs`, new `scene/modules.rs`, `car/system.rs`, `car.rs` | hashes; new tests: two systems of bodies hash the same twice; one system through `Modules` has the bits it has alone, with hooks on | medium |
| 2 | **`CarSet` inside `CarSim`**: system, layout, kits, roster, restarts, profile move into it; its methods take `&mut World`. `CarSim` keeps its public methods and calls them. `Layout::obstacles` is filled by `CarSim` only. No behaviour, no test edited | `car.rs` (lines 551 to 1442), new `car/set.rs` | hashes. Reset order as now: take the builds from the old cars, new world, ids, obstacles, cars | **high** (large; do it method by method) |
| 3 | **`CarsView`** (`Copy`: `&CarSet`, `&World`) with the reading methods; `CarRenderer`, `CarHooks`, `sound_binding.rs` take it in place of `&CarSim`; `CarLibrary` and `CarFiles` work on `CarSet` | `car/set.rs`, `car_renderer.rs`, `hooks.rs`, `car_model.rs`, `car_params.rs`, `slice/src/sound_binding.rs` | hashes, pictures, window; sounds by ear once | low |
| 4 | **`SceneModule`** and `Scene` with modules; joined catalog; `older` kinds looked up by name; `Module::open` returns `enum Opened { Stage, Scene }` for the time being. The runner of `game/tests.rs` becomes a test module with one moving kind | `scene.rs`, `scene/modules.rs`, `object.rs` (`join`), `level.rs`, `game/{stage,program,tests}.rs`, `module.rs` | hashes; tests: two test modules and obstacles in one level: build order, undo, save and load, names, events in module order, double kind name refused | medium |
| 5 | **The window side of a module** in `SceneApp`: layers, all-or-nothing shader reload, `WatchList::shaders` as `Vec`, files of several modules (at most 32), keys, input without a game, status, report, measurements. `FrameCost` gets the time of `acquire` | `scene/app.rs`, `app.rs`, `hot_reload.rs`, `render.rs`, `slice/src/sphere.rs`, `car_app.rs` (list type only) | pictures, window; tests of joined lists and of file indices | medium |
| 6 | **`CarLayer` stands alone**: it keeps what `InFrame` borrows (positions, near car, focus, count of debris) from `prepare` and is itself the `RenderLayer`; pipelines built and used in two calls. `CarRenderer` only wires it | `car_renderer.rs` | pictures byte for byte, `--frames 600` within the spread of runs | medium |
| 7 | **`CarModule`** implements `SceneModule` over `CarSet`, `CarLibrary`, `CarFiles`, `CarLayer`; its catalog holds the car only; `start()` is today's default scene; Tab, T, + and - return a `KeyAction` (set a property, with or without an undo step), because the layout is the engine's. No program uses it yet | new `car_module.rs`, `car_objects.rs`, `car_app.rs` | **the recorded table and the edit test run through `Scene` as well and give the same values** | **high** |
| 8 | **Games run on it:** `Cars::open` gives a `CarModule`; `cars::game` uses `scene::module`; `add_car` is `Scene::add` with a type | `game.rs`, `car_app/stage.rs` (deleted, its tests move), `tests/game.rs` | `tests/game.rs` unedited; hash of a game run as before; a car game in a window with F1 | medium |
| 9 | **`slice --car` runs on it:** `SceneApp::open(modules, folders, start file)`; `Cars` gets `with_type` and `with_hooks`. `CarApp` and `CarRenderer` are deleted. The headless run stays on `CarSim` | `slice/src/main.rs`, `car_app.rs`, `car_renderer.rs` | pictures, trace, window, `--profile` prints the same lines, hot reload of both shaders and a car file with a broken line in each | **high** |
| 10 | **Clean up:** editor and file tests of `car_editor.rs` and `scene_file.rs` run on `Scene`; `EditScene for CarSim`, `Stage`, `Opened` go; `Run` holds a `SceneApp` | `car_editor.rs`, `scene_file.rs`, `game/*`, `boundary.rs` | list the test names before and after: none lost without a word in the journal | medium (long) |
| 11 | **Acceptance.** A level with two cars, obstacles and a zone; a game moves a wall (`Tick::place`) while the cars drive; same hash twice, restart and level change as a fresh load; saved in the editor and loaded again | `crates/cars/tests/`, plans, `module.rs` table | everything once more | low |

Rules a coder agent will need in 7:

- `place` from the editor: if the layout had another pose there, write the layout and call `change`; if it had the same one (a car that has driven off is put back), call `put`. Never both: a stale copy in the module would later jump a car on an undo that has nothing to do with it.
- `change` compares with the list the module had before; new cars go in before old ones go out; the order inside follows `CarSim::set_cars`.
- A changed type is only noted by `change`; `before_frame` builds the car (today's `sync_car_type`), and reads all models while editing (today's `provide_assets`). `build` reads the models it needs.
- `begin` runs after a level is loaded and after a restart of a loaded level, not for the start scene (`level_launches`).

## 4. Risks

- **Prop places.** Cars know a box by its index in `World::props` and have room for `1 + MAX_OBSTACLES`. That holds while engine objects are at most 32 still boxes. M2 and S3 must change it to ids first, and cars ignore contacts with any other body (`collect_contacts`): a movable box would stop a car without denting it. (M2, 2026-12-24: the still bodies of models are numbered after the props, `world::Still`, without ids; movable models dent no car.)
- **Two copies of the scene logic** (`CarSim`, `Scene`) can drift. The shared table of hashes is the guard; new features go into `Scene` only.
- **Commits G2.2, G2.7 and G2.9** are the ones to review line by line. If a hash changes, stop and find the first differing tick; do not record a new value.
- **Pictures are compared by hand on one GPU.** The order of draw calls and uploads must not change, not even to a tidier one.
- **Modules can disturb each other** (hooks, collision groups, one 32-bit set of watched files). Only cars and a test module exist, so this is tested thinly.
- **Order of modules is part of a hash** and of a saved run. Changing the order of `.module()` calls is a different simulation; say so in its doc comment.
- **Fixed ids:** the default scene of the car program now has the car as object 1 (as loaded levels have), not 3. No hash or log shows ids; the constants `DEFAULT_*` stay for `CarSim`.
- `Phase::Step` of the profile will also contain other modules' time.

## 5. Questions for the owner

| # | Question | Recommendation |
|---|---|---|
| 1 | `Program::new("T", Cars::new())` becomes `Program::new("T").module(Cars::new())`. It breaks the present game API once, before anyone uses it | Yes |
| 2 | `Tick::place` moves from G4 into G1 (see the finding in section 3) | Yes; else the acceptance of G1 has to drop its zone event |
| 3 | A game with the cars module still refuses a level without a car (`least: 1`), so an empty yard cannot be loaded there | Leave it; allowing none means going through every "driven car" in `cars`, which is paused car work |

Without an answer, 1 to 3 are done as recommended.

## 6. Lua, project tree, user scripts

**Nothing has to be built for them now**, and these steps place nothing where it would have to move again:

- **Lua.** A script is one more `Game`; everything it calls is a method on a context. `place` takes and returns plain values. `Program` without a module and `SceneApp` without a game are what a stock player and editor need later; the list of modules is then data, in a fixed order.
- **Project file tree.** The asset index and `Folders` already are one place each. A tree needs the project's root and `scripts/` in `Folders`; `SceneApp` passes `Folders` on whole and must not take it apart into paths.
- **Scripts on levels and objects.** An object's script is a property with a text value. `object::Value` has no text and is `Copy`; M1 needs the same for a model's path. After G2 this is a change in the engine only, because layout, undo and saving are written once.
- **Kinds declared by a game or a file (C4).** `ObjectKind::called` and `bounds` are plain function pointers, which cannot carry data read at run time. C4 changes both fields to "fixed or function"; the joined catalog, made when the program opens, is the place that takes such kinds. Not now: it is cheap later.
- To keep: no car or game type in `Scene`, no path or script type in `SceneModule`, and no key codes in the `Game` trait.

## 7. Not verified

- Nothing was compiled. The signatures are from reading; expect changes where the borrow checker objects (`Scene` lends world and modules side by side, as `CarSim` does today).
- `car.rs` and `car_renderer.rs` were read in the parts named here and by search, not whole; the tests were read by name and use.
- That the car built once with the values of its file (G2.7) has the bits of today's build, change of values and rebuild (`CarFiles::start`). The hash of `default` decides it.
- That 11 more scripted runs keep the tests at a bearable length; if not, run them in release only.
- The number of sessions: 7 commits for G1 and 11 for G2 is a count, not a time.
