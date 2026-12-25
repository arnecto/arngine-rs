# Plan: from scene editor to an editor a game is built with

Status: written 2026-12-23 from `main` at `b98c642`, with `docs/PLAN_ENGINE_SPLIT.md` read on branch `claude/mystifying-cerf-75f279` at `08c70c3` (split steps 1 to 3 done, step 4 in progress). No code was changed or built. The owner accepted decisions 1, 3, 4 and 7 of section 8 on 2026-12-23; the others are open. The engine split up to step 7 is in `main` (`714b048`) and part A has started; section 2 and the file names in it describe the code before the split, section 4.1 says what changed. On 2026-12-24 the owner started own models (M1 to M3) ahead of S1, S2 and particles; section 6B says what of them is done.

Goal (owner): "also upgrade the editor itself, for now there are a few tabs, and I want a full engine one could work with". Read as: a person can import their own content, build a level, set up its rules' inputs (zones, properties), play it and hand the game to someone else, without touching engine code.

`docs/PLAN_EDITOR.md` (looks, layouts, themes, gizmo) is built and in `main`. This plan is about what the editor can do.

## 1. Summary

- Today the editor places two car types and six fixed boxes on a flat ground, moves the sun and saves the result. It cannot use a single file the author made.
- The largest gap is not a panel. It is that the engine cannot draw, collide or save an arbitrary model (a car model must follow fixed node and material names, and the sphere demo's loader reads only the first primitive of the first mesh). The split plan has no step that adds this either; it is steps M1 to M3 here.
- Order, all of it after the split's step 7: **A** console, model loading and asset list, **B** selection, copy and imported models, **C** level building (zones, properties, play, light, ground), **D** handing a game over (export, scripts).
- No new crate is required by any step. Optional ones are in section 7.

## 2. The editor today

Read in the code, not opened on screen.

| Candidate named to the owner | Today |
|---|---|
| Asset browser | Missing. The Add menu is a fixed list: Sedan, Crossover, six obstacles (`editor_ui/toolbar.rs`) |
| Importing own models | Missing. Only `assets/models/<type>.glb` for the two car types, with required names such as `Wheel_FL`, `Paint` (`car_model.rs`) |
| Sounds | `engine::audio` plays WAV; which sound plays when is code in `slice`. No editor UI |
| Textures | Read from glTF for the sphere demo; the car scene's renderer draws plain colours |
| Copy, duplicate | Missing |
| Multi-select | Missing: `Editor::selected` is one `Option<Object>` |
| Console | Missing. Messages go to stderr (`eprintln!`, about 47 lines in the crates); the status bar shows the last file result and car data errors |
| Zones and triggers | Missing |
| Object properties | Position and rotation; cars also type, driven and launch. No physics, material or sound settings |
| Light and sky | Sun azimuth and elevation only |
| Road, terrain | Missing: a flat 200 x 200 m box |
| Export, scripts | Missing |

Already there and worth keeping: docked and floating layouts, three themes, settings file, outliner with search, inspector, move and rotate gizmo with snap, undo and redo (100 steps, one snapshot of the layout each), scene list and safe saving, play and stop, hot reload of shaders and car data.

Limits a level builder reaches at once: 4 cars, **32 obstacles** (`car.rs`), objects kept within 96 m of the centre and 20 m high (`editor.rs`), no scale, no groups.

## 3. What other editors do

From their public documentation; nothing is copied. Short on purpose.

| Topic | Godot | Unity | Unreal | Taken here |
|---|---|---|---|---|
| Assets | A file dock; files put into the project are imported by themselves, with a small settings file beside each | A project window; a model dragged into the scene becomes a reusable instance | A content browser for creating, importing and organising | A bottom panel over the game's folders; a sidecar file for import settings |
| Model formats | glTF recommended; also `.blend` (through Blender), DAE, OBJ, FBX | FBX first; `.blend` and others through their own programs | Not on the page read | glTF and GLB only |
| Duplicate | Not on the pages read | `Ctrl+D` in the project window | Not on the pages read | `Ctrl+D`, `Ctrl+C`, `Ctrl+V` |
| Console | Output in a bottom panel | Errors, warnings and logs with filters, search, collapse, clear on play | Output log plus a separate message log for errors | One panel with levels, filter, collapse, clear on play |
| Zones | An area node with shapes, enter and exit signals | Colliders marked as triggers | Box, capsule and sphere trigger volumes | Named box, sphere and cylinder zones |
| Export | Export presets and downloaded templates | Build profiles per platform | Package the project for a platform | One button, one platform (the current one) |

Sources: [Godot first look](https://docs.godotengine.org/en/stable/getting_started/introduction/first_look_at_the_editor.html), [Godot import](https://docs.godotengine.org/en/stable/tutorials/assets_pipeline/import_process.html), [Godot 3D formats](https://docs.godotengine.org/en/stable/tutorials/assets_pipeline/importing_3d_scenes/available_formats.html), [Godot Area3D](https://docs.godotengine.org/en/stable/classes/class_area3d.html), [Godot export](https://docs.godotengine.org/en/stable/tutorials/export/exporting_projects.html), [Unity project window](https://docs.unity.com/en-us/engine/6000.0/manual/unity-editor/editor-windows-views-reference/project-view), [Unity model import](https://docs.unity.com/en-us/engine/6000.0/manual/assets-and-media/asset-types/models/importing/importing-model-files), [Unity console](https://docs.unity.com/en-us/engine/6000.0/manual/unity-editor/editor-windows-views-reference/console-window/console), [Unity build settings](https://docs.unity.com/en-us/engine/6000.0/manual/building-and-publishing/build-settings), [Unreal content browser](https://dev.epicgames.com/documentation/en-us/unreal-engine/content-browser-in-unreal-engine), [Unreal trigger volumes](https://dev.epicgames.com/documentation/en-us/unreal-engine/trigger-volume-actors-in-unreal-engine), [Unreal packaging](https://dev.epicgames.com/documentation/en-us/unreal-engine/packaging-your-project).

## 4. Relation to the engine split

| Split step | Gives the editor | So here |
|---|---|---|
| 3 (done) | A program states its folders and watched files | The asset list reads those folders |
| 4 (in progress) | World, static props, object ids, events | Console lines can name an object; wait for it before touching `car.rs` |
| 5 | Scene renderer with render layers | Imported models (M2) wait for it |
| 6 | Level format with typed objects and named zones; editor, gizmo and panels over object kinds and module sections | **Not repeated here.** Selection, copy, placing models, zone editing and properties all wait for it |
| 8 | `Game`, zone and timer events | Play in editor (C3) and game properties (C4) wait for it |
| 9 | Game UI, level change, saved progress | Export (D1) is useful after it |
| 10, 11 | Example game, licence, "first game" page | Export uses the licence check |

Two things step 6 could prepare cheaply; to pass to the split session, not to build here:

- The editor's selection as a list of object ids, even while it holds at most one.
- An object's properties as data (name, kind of value, range, default) rather than hand-written inspector sections only. The game, the editor and later Lua would all read the same list.

The format of zones and objects is step 6's; steps below add fields to it, with a new format version where needed.

### 4.1 The layout after step 7

- `crates/engine` holds the editor (`editor.rs`, `editor/`, `editor_ui/`, `level.rs`, `object.rs`, `zone.rs`, `render/`) and names no car (`boundary.rs` tests it). Other crates see only what `module.rs` lists. `crates/cars` holds the car scene (`car_app.rs`, `car_editor.rs`, `car_objects.rs`, `car_renderer.rs`).
- Part A is written in `engine` and tested without cars (the toy scene of `editor/toy.rs`); `cars` only changes where it logs.
- Both things section 4 asked of step 6 exist: the selection is a list (`Editor::selection`) and properties are data (`object::Property`). Zones are in levels and in the editor's object list. So S1 and C1 are smaller than written; re-check them when they start.
- The car scene is still the only program with the editor, so visible steps are tried there.

## 5. Where the editor runs

A game is Rust code, so its object types exist only inside its own program. Recommendation: **the editor stays part of the game's program** (split decision 9: a Cargo feature `editor`, off in a release). `cargo run` opens the editor on the game's folders. Later, a stock editor program with the engine and `cars` serves people who have no Rust code, which is what Lua games need.

A game's folder:

```
my-game/
  assets/models  assets/textures  assets/sounds  assets/shaders
  levels/*.json
  src/  (Rust)      scripts/  (Lua, later)
```

Levels name assets by path relative to `assets`, with `/`. A missing or broken asset is drawn as a marked box with a console error; never a panic. The sandbox keeps `scenes/`.

## 6. Steps

Sizes: S under half a session, M one session, L two or more. One subsystem per session; Sonnet coder agents implement, the main session reviews and checks.

Checks of **every** step: `cargo fmt --check`, clippy `-D warnings`, `cargo test --workspace`, all headless hashes unchanged, `--frames 120` exit 0, resize, minimize and close, journal entry, one commit. A visible step also updates the spec (`EXPERIMENT.md` 3.12) and is shown to the owner.

### A. Console, model loading, asset list

All of part A starts after split step 7 is merged into `main` (owner, 2026-12-23), so paths named elsewhere in this plan may have moved to `crates/cars`. "Waits for" below lists what else a step needs.

| # | Step | Size | Risk | Waits for | Acceptance |
|---|---|---|---|---|---|
| A1 | **Console**: an engine log (level, source, text, count of repeats, bounded memory) that still writes to stderr; a bottom panel with level filters, search, copy, clear, "clear on play"; error and warning counts in the status bar | M | low to medium (touches many files) | nothing else | Every former `eprintln!` of the engine reaches the panel and stderr with the same text; a broken shader, car data file or scene shows as an error; the same line each tick is one line with a count; no allocation per frame when nothing is logged |
| A2 | **Model loading** (no UI, no drawing): a whole glTF or GLB into engine data: nodes, meshes, primitives, base colour, textures, bounds | M | low | nothing else (new files) | Tests with shipped and hand-made files; broken, huge or external-path files give errors; limits on triangles and texture size are stated; the same file gives the same data on Windows and Linux |
| A3 | **Asset list**: an index of the game's folders (models, textures, sounds, levels), updated when files change; a read-only browser panel with search and folders; sounds can be played; a level opens with a double click | M | low | A2 for model facts (triangles, size) | Add, rename and remove of a file shows without restart; a folder of 1,000 files does not slow a frame; a broken file is marked |

### B. Selection, copy and own models

| # | Step | Size | Risk | Waits for | Acceptance |
|---|---|---|---|---|---|
| S1 | **Multi-select**: `Ctrl` click, `Shift` range in the outliner, box drag over the view; move, rotate (about the common centre) and delete the set; the inspector shows what they share | M | medium | split 6 | One drag of ten objects is one undo step; limits apply to the set as a whole; the driven car and last-car rules hold |
| S2 | **Copy and duplicate**: `Ctrl+D`, `Ctrl+C`, `Ctrl+V` (paste at the look point), the same in a right-click menu | S | low | S1 | New numbers and ids; properties copied; pasting past a limit says so; `Ctrl` does not also fly the camera down |
| S3 | **Room for real levels**: higher object and area limits, scale of props, folders in the outliner, save selection as a reusable prefab | M | medium | S1 | 500 props: outliner and picking stay smooth on the reference machine; old scenes give the same hashes |
| M1 | **Draw models** as level objects: a mesh and texture pipeline in the scene renderer, instancing, sun and shadows | L | **high** | split 5, 6, A2 | Pictures of the old scenes unchanged; frame time with 200 instances recorded; shadow range is stated |
| M2 | **Place and collide**: drag from the browser into the view; collider per asset (box by default, convex hull, or triangle mesh for still objects); still or movable | L | **high** | M1, A3 | Save, load and replay give the same hash on both systems; a car hitting a still model crumples as on a wall (checked by eye and hash); movable props are a separate commit |
| M3 | **Import without code**: drop files on the window (winit reports them) or give a path; they are copied into the game's folder; a sidecar file keeps scale, up axis and collider; a changed source file reloads | M | low | A3, M2 | A model exported from Blender appears, is placed and survives restart with no code change; a name clash asks; nothing is written outside the game's folder |

**S1 and S2 done** (2026-12-24, approved by the owner that day). As built: `EXPERIMENT.md` 3.12. Choices: a left drag from empty space is the box (the right button still turns the camera); rotation of a set is by the gizmo and keys only, not by fields; the launch keys of cars (+, -, T) still change the last chosen car alone; a paste or duplicate that any group has no room for adds nothing and warns in the console.

**Started by the owner on 2026-12-24**, ahead of S1 and S2 (overrides decision 3 of section 8) and ahead of G12a of `PLAN_ENGINE_GAPS.md`. State:

- **M1 done** (2026-12-24). An object of the kind `model` (`model_object.rs`) has a file path relative to `assets`, the box of the file, a pose and a size from 10 to 1000 percent, up to 500 in a level. It is drawn by `render/models.rs` (`assets/shaders/model.wgsl`): each file read and uploaded once, instanced, base colour and its texture, the scene's sun. Shadows are the scene's two maps: sharp within about 4.5 m of the point the scene is about (the followed car, else the middle of the ground), the wide one within 40 m of it; farther away a model casts none. A missing or broken file is a magenta striped box with one console error. Frame time with 200 crates is in the journal. Not read: alpha (all is opaque), texture wrap and filter settings, normal, metal and emissive maps (G13).
- **M2, the placing and saving half done** (2026-12-24). In the asset browser the icon of a model, or a double click on it, then a click on the ground places it on the bottom of its box, selected, as one undo step; Esc cancels. Picking, gizmo, delete, undo, object list and inspector work as for other objects; the level file keeps it (version 3, a new optional field `model`).
- **M2 done** (2026-12-24): each model has a body. **Collider** in the inspector: Box (default, the box of the level file, scaled), Hull or Mesh (made from the model file, the same in every run; a missing file, a hull of over 100,000 vertices, a mesh of over 50,000 triangles or a shape without volume gets the box, with a line in the log). **Motion**: Still (default) or Movable, with a mass of 100 kg per m3 of its box, 5 to 2000 kg; a movable mesh acts as a hull. Still models are crushed on by cars as walls are; a hull or a mesh leaves the box's imprint in the car only where the car is on the sides of its box. Movable models are pushed and are part of the hash, but do not dent a car (that needs crushing against moving bodies: cars count only still things and other cars). `Tick::place` moves a model, which a restart puts back.
- Differences from the M2 row: the collider is chosen per object and kept in the level, not per asset, as there is no file of settings for an asset before M3; drag from the browser was not made.
- **Drag from the browser** (2026-12-24): a model row is dragged into the view and let go over the ground, placed as by a click there; letting go over a panel, above the horizon or Esc cancels.
- **M3 not started:** drop or import from outside the game's folder, sidecar file. A file put into `assets` by hand is listed and can be placed. A changed file is read again in the editor once the asset browser has been opened; an object keeps the box it was placed with, so after a change of size, picking and the clamp use the old box.

Importing **cars** without code is not in M3: a car needs the fixed nodes, materials, hulls, fold lines and a data file, and the fold lines and panels are code (`car_type.rs`). Own cars are a separate plan after split step 7.

### C. Level building

| # | Step | Size | Risk | Waits for | Acceptance |
|---|---|---|---|---|---|
| C1 | **Zones** in the editor: **box done (2026-12-25)**, sphere and cylinder not done. Add box, sphere or cylinder, resize with handles, name it, see it (hidden in play) | M | low | split 6 | Names are unique; resize is one undo step; round trip through the file (the events themselves are split 8) |
| C2 | **Object properties**: physics (still or movable, mass, friction, bounce), material (colour, texture), sound (hit, constant loop with distance) | L, in three commits | medium; **high** for movable bodies against cars | M2 | Defaults leave old hashes unchanged; each value is limited and checked on load; visual and sound values do not change a hash |
| C3 | **Play the game** in the editor: Play runs the game's logic and UI, Stop restores the level | M | medium | split 8, 9 | After Stop the level is as before, saved progress is not touched; a game error is a console line, not a lost level |
| C4 | **The game's own objects and values** in the Add menu and inspector | M | medium | split 8, the property list of section 4 | A test game declares a kind with three values; they are edited, saved and read back without editor code |
| C5 | **Light and sky**: **done (2026-12-24)**. Sun colour and strength, sky colours (zenith, horizon), ambient tint and strength, fog, saved in the level; the Environment panel of the inspector | M | low | split 5 | Defaults give today's pictures pixel for pixel |
| C6 | **Lamps**: a limited number of point and spot lights without shadows | L | medium | C5 | Frame time with the maximum number recorded |
| C7 | **Roads**: a line of points on the flat ground becomes a road strip with its own colour and grip | M | medium (grip changes the simulation) | split 6, M1 | A level without roads keeps its hash; driving on and off a road is deterministic |
| C8 | **Terrain trial**: one fixed uneven ground, drive and crash on it, measure; no editing | M | **high** | split 4 | A written result: do wheels, debris, crumple and the flat-ground fix (`car/ground.rs`) hold |
| C9 | **Terrain editing**: brushes to raise, lower and smooth, paint of ground types | L, two or more sessions | **high** | C8 accepted | Undo per stroke; the file stays small; hashes as above |

### D. Handing a game over

| # | Step | Size | Risk | Waits for | Acceptance |
|---|---|---|---|---|---|
| D1 | **Export**: one button builds the game in release without the editor and puts the program, the used assets and levels, and their licence notes into a folder | M | medium | split 9, 11 | The folder runs on a clean machine with no repository; build output goes to the console; a failed build leaves no half-written folder. Needs the Rust toolchain on the author's machine; only the current system |
| D2 | **Lua scripts**: a script per level or object, listed in the asset panel, edited in the author's own text editor, reloaded on save; errors in the console with file and line | L | medium | Lua in the engine (its own plan and crate) | A broken script never panics and keeps the last good one. A code editor inside the engine is not proposed |

Also worth a small step when levels become valuable: autosave to a recovery file, and "New game" making the folder of section 5 from a template.

### E. Editor additions and level physics (owner, 2026-12-24)

The owner asked for these on top of parts A to D. Where a step above already covers part of one, only the rest is listed. Light and sky settings are C5 and C6: no new step, but C5 includes the panel for them and a preview sun and sky for a level that sets none. Ideas from the public documentation of Godot and Fyrox are noted in the table; nothing is copied.

| # | Step | Size | Risk | Waits for | Acceptance |
|---|---|---|---|---|---|
| E1 | **Menus and project settings**: a menu bar (File, Edit, Add, View, Help) and one project file (name, start level, window, physics defaults, layer names) with its panel (Godot keeps these in Project Settings) | M | low | nothing | Every toolbar command is in a menu with its key; a missing or broken project file gives defaults and a console line; D1 reads it |
| E2 | **Scene hierarchy**, simple variant: **done (2026-12-24)**. A tree in the object list, drag to re-parent, a child moves with its parent in the editor. An object only remembers its parent; positions stay in world space. **Attaching in play is not approved**: in play all objects are independent. Prefabs and the rest of G21 of `PLAN_ENGINE_GAPS.md` are not done | L | low (no hashes touched) | nothing | Old levels load flat and keep their hashes; one undo per drag; no cycles |
| E3 | **File tree with thumbnails**: A3 has folders and files; **done (2026-12-24)**: add a tree and small pictures of models and textures, made off the UI thread and cached | M | low to medium | M1 for models | 1,000 files do not slow a frame; a broken file shows a mark; a changed file gets a new picture |
| E4 | **"Add component" button** in the inspector for the parts of G3 (model, body, trigger, sound, light, particle emitter) | S | low | G3 | A part is added, edited, removed and undone without code |
| E5 | **Game camera view**: a camera object in the level and a small view from it beside the scene view | M | medium (a second pass each frame) | G5 | Both views show the same level; frame time recorded; the view can be closed |
| E6 | **Top, front and side views** (orthographic), a view gizmo and a floor grid (Godot snaps to an axis from its gizmo and toggles a grid) | M | low | nothing | Picking, gizmo and box select work in every view; the grid is not in the game |
| E7 | **Materials editor**: material files (colour, texture, roughness, metal, emissive) with a preview, assigned to models and boxes | L | medium | M1, G13 | A shared material changes every object that uses it; a missing one draws a marked colour |
| E9 | **Profiler panel**: frame time graph, time by phase, physics time, draw calls and triangles, from `profile.rs` and `stats.rs` | M | low | nothing | Costs nothing measurable when closed; no allocation per frame when open |
| E10 | **Physics of an object** in the inspector, beyond C2's still or movable, mass, friction and bounce: body type (static, dynamic, moved by the game, trigger), damping, collider shape, physics material file, layer | M | medium to high | C2, M2 | Set without code; defaults leave old hashes unchanged; values are limited and checked on load |
| E11 | **Physics of a level** (Godot: project settings): gravity, default material, named layers and which collide | M | medium (determinism) | E10, E1 | Stored in the level, so every player of a level has the same; the default is today's value and keeps the hashes. Car code computes debris and lattice with the constant gravity: changing that is car work, decided then |

No new crate is planned. Thumbnails needed none (E3): PNG and JPEG are decoded by the `image` support of `gltf`.

Suggested place: E6, E9 and E1 depend on nothing and can be taken between large steps; E3 after M1; E4 and E10 with G3 and C2; E11, E5, E7 and E2 after them.

### Suggested order

1. A1 (visible first), then A2, A3.
2. M1, the rest of M2, M3 (owner, 2026-12-24; started).
3. S1, S2, then S3.
4. C1, C5, C2, C3, C4.
5. D1.
6. C7, C8, then C9 if the trial holds; C6 and D2 when wanted.

Rough total: about 30 sessions if L is taken as two or three **(estimate from the sizes, weak)**.

## 7. Crates

None is required. `gltf`, `egui`, `rapier3d` (colliders, height fields), `notify`, `kira` and `serde_json` are in the tree. Each of these would need the owner's approval and a decision-log row:

| Crate | Would give | Verdict |
|---|---|---|
| `rfd` | The system's "open file" dialog | Optional at M3; dropping files and typing a path work without it |
| `log` (already in `Cargo.lock` through other crates) | Messages of `wgpu` and other libraries in the console | **Decided:** added after A1 (owner, 2026-12-23): warnings and errors of libraries appear in the console |
| `egui_dock` | Panels dragged and tabbed freely | Not now; revisit if the bottom panel, outliner and inspector feel cramped on 1280 x 720 |
| `mlua` | Lua | Belongs to the Lua plan |

## 8. Decisions for the owner

| # | Question | Recommendation or decision |
|---|---|---|
| 1 | Editor inside the game's program, or a separate program? | **Decided:** inside the game's program (owner, 2026-12-23). A stock editor program for Lua games stays a later proposal |
| 2 | When does part A start? | **Decided:** after split step 7 is merged into `main` (owner, 2026-12-23); not beside the split, as first proposed |
| 3 | After A: copy and multi-select first, or own models first? | **Decided:** multi-select and copy (S1, S2) first (owner, 2026-12-23). **Changed:** own models first (owner, 2026-12-24) |
| 4 | Model formats | **Decided:** glTF and GLB only (owner, 2026-12-23) |
| 5 | How files are brought in | Drop on the window; add `rfd` only if that proves awkward |
| 6 | Capture library messages with `log`? | **Decided:** yes, warnings and errors (owner, 2026-12-23) |
| 7 | Roads or terrain first? | **Decided:** roads before terrain (owner, 2026-12-23); terrain only after the trial C8 (proposed) |
| 8 | Export needs the Rust toolchain: acceptable? | Yes for Rust games; Lua games later get a ready-built player |
| 9 | Are movable props (crates, barriers that fly) wanted early? | Yes in a destruction game, but as their own commit after still props (M2) |

## 9. Not verified

- Nothing was built or run; the editor was not opened. Section 2 is from reading the code, parts of it by search.
- Split steps 4 to 11 are taken from their plan; their code does not exist or was not read.
- That `rapier3d` 0.36.1 height fields, triangle meshes and convex decomposition give the same results on both systems, and behave with the cars' contact hooks, was not checked. The same for movable bodies against the crumple code.
- winit 0.30.13 has `DroppedFile` (read in its source); whether drops reach the window on the owner's machine, or through the egui layer, was not tried. It gives no drop position on Windows as far as known.
- The crate notes: `rfd` and `egui_dock` versions were not looked up.
- The other editors' behaviour comes from a subagent's reading of the linked pages. Play mode, drag into the level (Unreal) and multi-select were mostly not described on them; nothing here depends on that.
- Sizes are estimates.
