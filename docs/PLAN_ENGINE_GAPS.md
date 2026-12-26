# Plan: what the engine lacks to be an engine for making games

Status: written 2026-12-23 from `main` at `f125542` (engine split steps 1 to 9, editor part A). No code was changed, built or run. Nothing here is approved yet; the decisions are in section 6. Since then **G1 is done** (2026-12-23) and **G2 is done** (2026-12-24, both in `PLAN_SCENE.md`), so what sections 2 and 4 say of them is history. **G5 is done** (2026-12-26): camera, field of view, mouse look and buttons; the position of a free cursor is left (section 4). **G6 is done** (2026-12-26): characters that walk.

Question (owner, translated): "what functionality is the engine itself missing? I want it to be professional, like Unity, Unreal and Godot".

This plan lists the gaps and orders them. It does not repeat `PLAN_EDITOR_FULL.md` or `PLAN_ENGINE_SPLIT.md`: where a step is already there, it is named by its number (S1, M2, C5, D1, split 11) and only its place in the order is given. New steps here are G1, G2 and so on.

## 1. Summary

- **The bar.** A small, solid 3D engine whose strength is destruction is realistic. Parity with Unity, Unreal or Godot is not: they are the work of large teams over many years, and most of what they offer (several renderers, global illumination, consoles, mobile, web, visual scripting, a store) is not proposed here. The useful measure is: **can one person make a small 3D game with this engine without touching its code?** Today the answer is no.
- **The largest gap was not on the earlier list.** The only game module outside tests is the car one (`crates/cars/src/car_app/stage.rs`). `Program::new` needs a module, so a game without cars has to write its own program, renderer glue and level loading. The engine has the parts (world, renderer, levels, editor base) but not the program that puts them together.
- **Modules do not compose.** A scene has one module, one `world::System` and one `object::Catalog` (split steps 4, 6 and 8). So generic things added for "any game" would not be available in a car game, which is the owner's game. This is the main architecture decision.
- **The game API can watch and command cars, but cannot build a game of its own objects.** It cannot spawn, move, remove or push an object, cast a ray, place the camera or read the mouse (`crates/engine/src/game/context.rs`).
- Then come content (own models in a level), feel (gamepad, sound, UI), looks and handing a game over.

Corrections to the list the owner was told from memory:

| Claim | Checked |
|---|---|
| No own models placed in a level | Right. A whole glTF model loads (`model.rs`) and is listed, but nothing draws it |
| No gamepad | Right. Actions are keys only (`game/actions.rs`); winit 0.30.13 has no gamepad events (searched its source) |
| No Ukrainian UI | **Partly wrong.** The default UI font (Ubuntu Light, in `epaint_default_fonts` 0.38.1) has every Ukrainian letter, so a game can show Ukrainian text (read from the font file, not tried on screen). Missing: a translation system, and the engine's own texts (editor, pause menu) are English |
| No game export | Right as a feature. A release build copied by hand next to `assets` and `scenes` would probably run, because folders are searched from the program's folder upwards (`assets.rs`); not tried |
| No licence or first-game guide | Right: no `LICENSE` file; `README.md` has a few paragraphs on games |
| No animation, character controller, lamps | Right |
| Probably no game-spawned dynamic bodies | Right for games. A module can add bodies (`World::physics`) |
| Probably no particles | Right for the engine. Debris and sparks are car code (`crates/cars/src/debris.rs`) |
| Probably no component system | Right: objects are a kind with a few properties (`object.rs`). `hecs` is used by the sphere demo only |

## 2. Have, partly, missing

Paths are under `crates/engine/src/` unless noted. "Have" means it is in the code, not that it was tried for this plan.

### Scene and objects

| Item | State | Where, or what is missing |
|---|---|---|
| Objects in a level, saved and loaded | have | `level.rs`, `object.rs` |
| Object kinds with properties, shown by the editor without UI code | have, for modules | `object.rs`, `editor_ui/inspector.rs` |
| Kinds and values declared by a game | missing | C4 |
| Static obstacles (6 kinds, at most 32) | have | `obstacle.rs` |
| Named zones with enter and leave events | have | `zone.rs`, `game/event.rs`. They notice an object's origin only |
| Zones added, resized and drawn in the editor | partly | listed, moved, turned, deleted; the rest is C1 |
| Composable parts of an object (model, body, sound, light) | missing | G3 |
| Parent and child hierarchy | missing | levels are a flat list |
| Prefabs | missing | S3 has "save selection as a prefab" |
| Generic scene program (play a level without a module of one's own) | missing | G1 |
| Several modules in one scene | missing | G2 |
| Level size | partly | 96 m from the centre, 20 m high (`placement.rs`) |

### Game API

| Item | State | Where, or what is missing |
|---|---|---|
| Fixed step, events, timers | have | `game.rs`, `game/run.rs` |
| Pause, restart, level change, quit | have | `game/context.rs` |
| Saved progress | have | `game/save.rs` |
| Headless run and state hash for tests | have | `game/headless.rs` |
| Spawn, remove, move, push objects; read velocity | have | `Tick::spawn`, `remove`, `place`, `apply_impulse`, `velocity` (`scene/runtime.rs`); models only are spawned |
| Ray and shape queries | partly | `Tick::ray` (`scene/queries.rs`); no shape queries |
| Collision events | have | `Event::ContactBegan`, `ContactEnded`, `Impact` and what a module reports; ground contacts are not told |
| Camera | have | follows an object, or stands where the game puts it, with a field of view and a lean: `follow`, `set_camera` (G5, done) |
| Random numbers for games, game state in the hash | missing | open since split step 8 (`random.rs` is module level) |

### Assets

| Item | State | Where, or what is missing |
|---|---|---|
| glTF/GLB to engine data, with limits on broken files | have | `model.rs`, `model/` (base colour and its texture only) |
| Index, browser, hot reload of the game's folders | have | `asset_index.rs`, `editor_ui/browser.rs` |
| Draw, place, collide, import a model | missing | M1, M2, M3 |
| Normal, metal/rough, emissive maps | missing | G13 |
| Skins and animations from glTF | missing | G17 |
| Sounds other than WAV | missing | `Cargo.toml`: `kira` with `wav`, `pcm` only |
| Fonts and pictures for a game's UI | missing | G11 |
| Stable asset ids (rename without breaking levels) | missing | not needed while levels name paths; revisit with prefabs |

### Rendering

| Item | State | Where, or what is missing |
|---|---|---|
| Sun with two shadow maps, sky gradient, hemisphere ambient, distance fade | have | `render.rs`, `shadow.rs`, `assets/shaders/scene.wgsl` |
| Instanced meshes, module render layers, shader hot reload | have | `render/`, `shader.rs` |
| Materials | partly | one colour and a checker per prop (`PropLook`); no textures in the engine's scene renderer (the sphere demo has one, `crates/slice/src/renderer.rs`) |
| Sun azimuth and elevation in a level | have | `sun.rs` |
| Sun colour and strength, sky colours, ambient light, fog | have | `environment.rs`, the `environment` section of a level (C5) |
| Point and spot lights | missing | C6 |
| Anti-aliasing | missing | `sample_count: 1` (`gpu.rs`) |
| Screen effects | have | one pass over the finished scene, off by default: wide lens, vignette, grain, fringes, exposure, contrast, less colour, smear (`render/post.rs`, `Tick::set_screen_effect`) |
| HDR, tone mapping, bloom, ambient occlusion | missing | `shoulder` in `scene.wgsl` only rounds off highlights |
| Particles | missing | G12a, G12b |
| Level of detail | missing in `main` | unmerged: `feature/lod-select`, `feature/lod-simplify` with `PLAN_LOD.md` |
| View culling | missing | none found by search; shadow maps have a test (`render.rs`) |
| Terrain, roads | missing | C7 to C9 |
| Skeletal animation | missing | G17, G18 |

### Physics for games

| Item | State | Where, or what is missing |
|---|---|---|
| Deterministic fixed step on Windows and Linux, ground contact fix | have | `world.rs`, `world/ground.rs`, `base.rs`; `rapier3d` with `enhanced-determinism` |
| Static boxes | have | `world.rs` |
| Dynamic bodies in levels and from games | missing | M2 (movable), C2, G4 |
| Colliders from models (hull, mesh) | missing | M2 |
| Trigger volumes with real shapes (body against zone) | partly | zones test a point |
| Character controller | have | `world/character.rs`, `Tick::spawn_character`, `walk`, `jump` (G6, done); no crouching, swimming, ladders or riding on what moves |
| Joints for games | missing | used by car parts only (`crates/cars/src/parts.rs`); G7 |
| Destruction of anything that is not a car | missing | G8 |

### Audio

| Item | State | Where, or what is missing |
|---|---|---|
| One-shots and loops, position, volume, pitch, never fatal | have | `audio.rs`, `game/context.rs` (12 one-shots, 8 loops) |
| Volume groups (music, effects), music streaming, effects | missing | G9 |
| Sounds set on objects in the editor | missing | C2 |

### Input

| Item | State | Where, or what is missing |
|---|---|---|
| Named actions bound to keys, up to 4 players in the data | have | `game/actions.rs` (a window has one player) |
| Gamepad, analog values | missing | G10 |
| Mouse position, buttons, look, cursor lock | partly | buttons, look and cursor lock are there (G5, done); the position of a free cursor is not |
| Rebinding by the player | missing | G10 |

### Game UI and localisation

| Item | State | Where, or what is missing |
|---|---|---|
| Panels at nine places with text, title, bar, button; pause menu | have | `game/ui.rs` |
| Anything else in Rust | partly | `raw_ui` lends egui; not for scripts |
| Pictures, custom fonts, slider, toggle, text field, screen layout | missing | G11 |
| Window settings (size, fullscreen, vsync, quality) from a game | missing | fixed 1280 x 720 (`game/program.rs`); G9b |
| Translation | missing | G11 |

### Scripting, export, platforms

| Item | State | Where, or what is missing |
|---|---|---|
| Lua | missing | decided on branch `docs/languages` (not in `main`); D2 |
| API shaped for a script (plain values, names, ids) | have | `game.rs` |
| Windows and Linux built and tested | have | `.github/workflows/ci.yml` |
| Linux window on a real screen; macOS; web; mobile | not verified / missing | only Windows and Linux are in scope |
| Export of a game | missing | D1 |
| Release build without the editor | have | feature `editor` |

### Editor, tooling, docs, tests

| Item | State | Where, or what is missing |
|---|---|---|
| Object list, inspector, gizmo, snap, undo, themes, layouts | have | `editor.rs`, `editor_ui/` (car scene is the only program with it) |
| Console, asset browser, play and stop | have | `log.rs`, `editor_ui/console.rs`, `editor_ui/play.rs` |
| Multi-select, copy | missing | S1, S2 (one selection today) |
| Play that runs the game's rules from the editor | partly | F1 in a game pauses and edits; C3 |
| Profiler for the game's author | partly | times by phase for runs (`profile.rs`, `stats.rs`), no panel |
| Debug drawing (colliders, zones, rays) | missing | G14 |
| "New game" template | missing | G15 |
| Tests without a GPU, engine knows no car | have | `boundary.rs`, `game/tests.rs`, `model/tests.rs` |
| Picture tests in CI | missing | pictures are compared by hand |
| API reference, guide, licence, versioning | missing | split 11 |

## 3. Compared with Godot, for a small 3D game

From the [feature list](https://docs.godotengine.org/en/stable/about/list_of_features.html) and the intro of [Your first 3D game](https://docs.godotengine.org/en/stable/getting_started/first_3d_game/index.html), read by a subagent (part of the first page as a summary). No code was copied.

| A small Godot 3D game leans on | Here |
|---|---|
| A scene tree; a player or an enemy saved as a scene and instanced | flat list, no instancing from games (G1, G4, S3) |
| Character, rigid, static bodies; areas; joints | static boxes and point zones (M2, G4, G6, G7) |
| PBR materials, omni and spot lights, sky, fog, tone mapping, glow, anti-aliasing, particles | sun, one colour per box (M1, C5, C6, G12a, G13) |
| Animation of characters and properties | none (G17, G18) |
| Audio buses; WAV, Ogg, MP3 | WAV one-shots and loops (G9) |
| Input map with gamepads and remapping | keys (G10) |
| Control nodes, themes; translation from CSV or gettext | panels with text, bar, button (G11) |
| GDScript or C# without building the engine | Rust with the toolchain; Lua later (D2) |
| Export to desktop, web, mobile | none (D1, desktop only) |
| MIT licence, built-in reference | no licence yet (split 11) |

Where this engine can be better and Godot gives nothing ready: built-in deformation and breaking, and runs that repeat exactly. That is what to protect while filling the gaps.

## 4. Stages and steps

Sizes: S under half a session, M one session, L two or more. One subsystem per session; Sonnet coder agents implement, the main session reviews and checks. Checks of every step are those of `PLAN_EDITOR_FULL.md` section 6 (fmt, clippy, tests, hashes unchanged, `--frames 120`, resize and close, journal, one commit).

### Stage 1: a game without cars

| # | Step | Size | Risk | Waits for | New crate | Acceptance |
|---|---|---|---|---|---|---|
| G1 | **The engine's own scene program**: a level with obstacles and zones, renderer, cameras, editor and game API, with no module to write. An empty game is under 20 lines | L | medium to high (new code that doubles parts of `car_app.rs`) | nothing | no | A test game without `cars` loads a level, gets a zone event, repeats its hash; it opens in a window with the editor |
| G2 | **Modules add to that scene**: cars become a system, a render layer and catalog entries on top of it, so engine objects exist in a car game too. Includes several systems per step and a joined catalog | L, two or more | **high** (order of bodies, hashes, editor) | G1 | no | Every car hash and picture unchanged; a level holds cars and engine objects |
| G4 | **Game API for objects** (objects done 2026-12-25; seeded random and game values in the hash open): spawn and remove, pose, velocity, impulse, ray query, contact events, seeded random, game values in the hash | L | medium; **high** for determinism of spawning | G1 (G2 for car games) | no | A headless test spawns, pushes and removes objects and gets the same hash twice and on both systems |
| G5 | **Camera and mouse** (done 2026-12-26 but for the position of a free cursor, which clicking in a scene seen from above would need): set eye, target and field of view; first-person and fixed cameras; mouse position, buttons, look, cursor lock | M | low to medium | G1 | no | Mouse input is part of the step's input, so a recorded run repeats |

G1 before G2 is deliberate: G1 gives a car-free program to design against; G2 then moves the cars onto it. If G2 is wanted at once, do them as one design first.

### Stage 2: things to put into it

| # | Step | Size | Risk | Waits for | New crate | Acceptance |
|---|---|---|---|---|---|---|
| S1, S2 | Multi-select, copy (owner: before own models) | M, S | medium, low | nothing | no | as in `PLAN_EDITOR_FULL.md` |
| M1 to M3 | Draw, place, collide, import own models; movable bodies | L, L, M | **high**, high, low | M1: G1 decides where it is drawn | no | as there |
| G3 | **Object parts**: an object is a transform plus optional built-in parts (model, body, trigger, sound, light), edited in the inspector. Joins C2 and C4 | L | medium | G2, M2 | no | A crate that is movable and sounds on a hit is made in the editor without code; old levels load |
| C1, C4, C3 | Zone editing; the game's kinds and values; play in the editor | M, M, M | low to medium | G1, G3 for C4 | no | as there |
| G6 | **Character controller** (walk, jump, slopes, steps; done 2026-12-26, on rapier's shape casts and not on its controller, see `EXPERIMENT.md`) | M | medium | G4, G5, M2 | no | A walking test game; deterministic |
| G14 | **Debug drawing**: colliders, zones, rays, contact points | S | low | M1 | no | Toggled in the editor; off in release |
| S3 | Higher limits, scale, folders, prefabs | M | medium | S1 | no | as there |

A full component system with user-defined components is **not** proposed now (decision 3).

### Stage 3: how it feels to play

Independent of each other; any can be taken as a break between large steps.

| # | Step | Size | Risk | Waits for | New crate | Acceptance |
|---|---|---|---|---|---|---|
| G10 | **Gamepad**, analog axes, dead zones, rebinding saved per player | M | low to medium; analog values enter the step input, which the network plan also reads | nothing | **yes: `gilrs`** | Keys behave as before; a stick steers in part; unplugging does not crash. Car analog steering is car work |
| G9 | **Audio groups and music**: volumes for music and effects, a streamed track, Ogg | M | low | nothing | **features of `kira`** (`ogg`, which brings `symphonia`) | Volumes are kept between runs; a broken file is silent and reported |
| G9b | **Window and quality settings** from a game: fullscreen, size, vsync, shadows | S | low | nothing | no | Changed at run time without a restart |
| G11 | **Game UI**: pictures, own font, slider and toggle, menus; texts by key from a language file | L | low | nothing | no | An example shows a main menu in Ukrainian and English; the engine's pause menu can be translated |
| G12a | **Own particle system with physical debris** (G12a done) (owner, 2026-12-24): sparks, debris, dust, smoke and shards that fall and bounce off the ground and still boxes; simulated by the engine, drawn instanced with `wgpu` | M to L | medium | G2 (done) | no | Visual only: never read by the simulation, in no hash, so lockstep is not affected; fixed upper number with frame time recorded at it; car pictures without emitters unchanged |
| G12b | Emitters placed in the editor and started by games | M | low | G12a | no | Saved in the level; a game starts a burst at a point; E4 adds an emitter to an object with G3 |

About G12 (owner, 2026-12-24): heavy things stay bodies of Rapier (M2); particles are for the many small ones. No PhysX and no new crate. They are computed on the CPU first; a compute shader is possible later, since results need not agree between machines. The car's own debris and sparks (`crates/cars/src/debris.rs`) stay as they are while car work is paused.

G12a goes in three steps, so that effects work by default and a game can switch them off, add its own and program them without editing the engine (owner, 2026-12-24):

1. **Core, built-in effects and switches: done.** Sparks, dust and shards (`effects.rs`), emitted on impacts of placed models, still or movable; on by default, switched in all or one by one by `Program` and the game contexts. Smoke is not among them yet.
2. **Own effects described in data files, with hot reload: done.** `assets/effects/<name>.json` (`docs/EFFECTS.md`) changes a built-in effect or adds one with a trigger on the same impacts (least speed, model, built-in effects it replaces).
3. **A Rust game API to emit and program effects: done.** Bursts and emitters by name or from an `Effect` built in code, a `fn` behaviour per particle, `Event::Impact` (`docs/EFFECTS.md`); no `wgpu` or `rapier` types. No Lua.

The owner started own models (M1 to M3 of `PLAN_EDITOR_FULL.md`, where their state is) on 2026-12-24, ahead of G12a. G12a was approved later that day, in the three steps above.

### Stage 4: how it looks

| # | Step | Size | Risk | Waits for | New crate | Acceptance |
|---|---|---|---|---|---|---|
| C5 | Sun colour, sky, ambient, fog in the level | M | low | nothing | no | Defaults give today's pictures pixel for pixel |
| C6 | Point and spot lamps without shadows | L | medium | C5 | no | as there |
| G16 | **Anti-aliasing and tone mapping** (MSAA first) | M | medium: changes all recorded pictures once | M1 | no | New reference pictures; frame time on the reference machine; can be turned off |
| G13 | Materials: normal, metal/rough, emissive | L | medium | M1 | no | A shipped model looks as in Blender by eye |
| G20 | **Level of detail and view culling**: finish `PLAN_LOD.md` from its branches | L | medium | M1 | no | as in that plan |

### Stage 5: other people can use it

| # | Step | Size | Risk | Waits for | New crate | Acceptance |
|---|---|---|---|---|---|---|
| split 11 | Licence, rustdoc on the game API, "first game" page | S to M | low | G1 (the page should not need cars) | no | as there |
| D1 | Export a folder that runs on a clean machine (no console window, icon, licences) | M | medium | split 11 | no | as there |
| G15 | "New game" template | S | low | G1, D1 | no | The new folder builds and runs as it is |
| G19 | Picture tests and an example game built in CI | S to M | medium (GPU in CI is not certain) | split 10 | no | A changed picture or a broken example fails a check |

Split step 11 is small and can be done much earlier for the licence alone.

### Stage 6: later

| # | Step | Size | Risk | New crate |
|---|---|---|---|---|
| G17 | Load skins and animations from glTF, draw a skinned mesh | L | **high** | no |
| G18 | Play, blend and switch animations; animate object properties | L | medium | no |
| G21 | Parent and child objects, prefab instances that follow their source | L | **high** (level format, editor, undo) | no |
| G7 | Joints placed in the editor and made by games | M | medium | no |
| G8 | **Breakable objects** that are not cars: pre-cut pieces that come loose, as data on an object | L, plus a trial first | **high** | no |
| D2 | Lua | L | medium | **yes: `mlua`**, own plan |
| C7 to C9 | Roads, terrain trial, terrain editing | M, M, L | as there | no |

G8 is the destruction strength for everything that is not a car. It could be moved up to follow M2; it is here because car and deformation work is paused and it needs own models first.

## 5. Order, and the earlier suggestion

Suggested earlier: objects and components; own models with materials and physics; lights and sky; gamepad and audio; animation and Lua.

| Judgement | Reason |
|---|---|
| "Objects" first is right, but the first need is a scene without cars and composition (G1, G2), not components | Without them a second game cannot start, and anything generic stays outside the car game |
| A component system is not needed first | Built-in parts (G3) cover a small game and do not fix a large design early |
| The game API (G4, G5) was missing | It is what makes spawned objects, pickups, projectiles and other cameras possible |
| Models with physics second: right. Full materials can wait | M1 and M2 are the two highest risks; do not add PBR to the same step |
| Lights and sky: C5 is cheap and can come any time | Lamps and tone mapping are not needed to make a game |
| Gamepad and audio need not wait for stage 4 | They depend on nothing |
| Export and licence were missing | They are what "others can use it" means |
| Animation and Lua last: right | Animation needs M1 to M3; Lua needs a game API that has stopped changing |

The editor additions E1 to E11 are in `PLAN_EDITOR_FULL.md` section 6E.

**Path to the first game made in the editor:** G1, G2 (done), M1, M2, M3 (started, owner, 2026-12-24); then, proposed, G12a, S1, S2, G4, G3, C1, C4, C3, then split 10 (the example game, built in the editor), then split 11 and D1. G5, G10, G9, G11 and C5 are fitted in between. That is about 15 steps, several of them L.

After that step 10 follows the editor being ready, as the owner asked.

## 6. Decisions for the owner

| # | Question | Recommendation |
|---|---|---|
| 1 | Is the goal "a small 3D engine strong in destruction, Windows and Linux", not parity with the big three? | Yes. Say it in the README, and judge each step by whether a small game needs it |
| 2 | Does the engine get its own scene program, with modules adding to it (G1, G2)? It changes the architecture | Yes, inside `crates/engine`, no new workspace crate. It is the step that becomes more expensive the longer it waits |
| 3 | Object model: fixed built-in parts plus the game's values, or a component system (ECS) that games extend? | Built-in parts now (G3). Revisit when a real game cannot be written with them |
| 4 | Gamepad crate `gilrs`? | Yes, at G10, after checking its current version and Windows behaviour |
| 5 | Ogg Vorbis through a `kira` feature? | Yes, at G9; music as WAV is too large to ship |
| 6 | Licence | `MIT OR Apache-2.0` (as split decision 10). The sounds are CC0 (`assets/sounds/SOURCES.md`); confirm the models are the owner's own work |
| 7 | Keep "multi-select and copy before own models"? | Keep if level building hurts now. Otherwise move S1 and S2 after M2: with no own models there is little to copy |
| 8 | When may breakable objects (G8) start? Is it "car work" that is paused? | After M2, as engine work, with a short trial first |
| 9 | Web export in the future? | No for now. It would limit several choices (threads, file watching, saves) |

## 7. Not verified

- Nothing was built or run; the editor and games were not opened. "Have" rests on reading code, much of it by module header, public items and search, not every line.
- The sizes and risks are estimates. The sum in section 5 is a count of steps, not of time.
- Ukrainian text: only the font file's character map was read; input of Ukrainian text in egui and layout were not tried.
- That a hand-copied release build runs on another machine.
- `gilrs`: its version and behaviour were not looked up. `rapier3d`'s character controller exists in 0.36.1; its determinism was not checked, nor that of hull and mesh colliders. (G6 checked the runs of characters on mesh colliders: the same twice on Windows; Linux not.)
- GPU picture tests in CI.
- Godot: two public pages, partly as a summary; Unity and Unreal were not read again for this plan (see `PLAN_EDITOR_FULL.md` section 3).
- The unmerged LOD branches were seen only as commit lists and changed files.
