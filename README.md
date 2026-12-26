# arngine-rs

A game engine written in Rust, with a car-crash prototype built on top of it: a step towards a car-destruction game. The project is in active development and the name is a working name.

## Features

- A window, a camera and a fixed-step simulation that is separate from rendering.
- 10,000 instanced entities, and an optional rigid-body physics mode (rapier3d).
- Sun lighting and shadow maps.
- Hot reload of shaders, meshes and car data; a broken file is logged and does not crash the program.
- A car you can drive and crash:
  - a permanently deforming body: a lattice structure, dents, creases and a shape that follows the obstacle;
  - parts that come loose and fall off, glass that cracks, flying debris;
  - damaged steering and suspension when the frame bends;
  - scratched and chipped paint;
  - sounds.
- A scene editor: place the car and obstacles, set the launch speed, undo, save and load.
- A deterministic simulation, checked with a state hash from headless runs.

## Run it

You need a recent stable Rust toolchain (edition 2024) and a GPU supported by [wgpu](https://wgpu.rs). On Linux, install the ALSA headers first (`libasound2-dev` on Ubuntu). Run the commands from the repository root, because assets are loaded from there.

The engine demo (10,000 entities):

```sh
cargo run --release -p slice
```

The car-crash prototype:

```sh
cargo run --release -p slice -- --car
```

A prepared crash:

```sh
cargo run --release -p slice -- --car --scene scenes/test-thin-front.json
```

All options: `cargo run --release -p slice -- --help`.

## The engine program

`arngine` is the engine on its own: it opens in the editor on an empty level (ground only).

```sh
cargo run --release -p arngine
```

It needs the `assets` folder above the program or the current directory, and saves levels in a `levels` folder beside it. The program builds and edits levels, plays built-in examples, and plays projects whose rules are a script (below). Games can also be written in Rust, as the examples are. `--help` lists the options.

The `Examples` menu of its toolbar starts `Car game` and `Wreck minute`. They are separate programs that must lie beside `arngine`; build all of them first with `cargo build --release`. A second game on the same API, an obstacle course against the clock, is not in the menu yet: `cargo run --release -p obstacle-course` (see `examples/obstacle-course/README.md`).

### Projects

A project is a folder of its own:

```
MyGame/
  project.json   {"version": 1, "name": "MyGame", "start_level": "main"}
  levels/        the level files
  assets/        models/, sounds/, effects/
  scripts/       main.luau, the rules of the game (optional)
```

In `arngine`, `Project > New project...` asks for an empty folder and makes these in it; the folder's name is the project's. `Project > Open project...` asks for the folder of one. Each of the two opens in a new window, and the old one closes unless its level has unsaved changes. From the command line: `arngine --project <dir>`.

`start_level` is optional: the level opened with the project. The first level saved into a project without one becomes it. Fields of `project.json` that `arngine` does not know are kept. Models, sounds and effects come from the project's `assets`; shaders stay with the program and are not copied. A new project has no models: copy `.glb` or `.gltf` files into `assets/models`.

### Making a map in Blender

One `.glb` file is a whole level. In the editor of `arngine`: `Project > Import map (.glb)...`, choose the file, then `Save`. The file is copied into `assets/models` (of the project, if one is open). `assets/models/test_map.glb` is a small sample.

Work in metres, around the middle of the world. What an object is called says what it is for:

| Object in Blender | Name | In the game |
|---|---|---|
| any mesh | any other name | what is seen |
| mesh | `col_floor`, `col_wall`, ... | only collided with, never seen |
| empty (`Add > Empty`) | `spawn_1`, `spawn_2`, ... | a start point; it faces along its red X axis |
| empty, best shown as a cube of size 1 m | `zone_goal`, `zone_...` | the zone `goal`: a box 2 m wide at scale 1 |

- **Collision.** With any `col_` mesh, only those collide: make them simple boxes and ramps. Together they may have 50,000 triangles. Without one, everything that is seen collides, with the same limit.
- **Looks.** About 100,000 triangles at most for what is seen. The map must lie within 100 m of the middle, and its zones and start points within 96 m and 20 m of height.
- **Zones** may be turned in any way. Size them with *scale* (S), not with the display size of the empty, which is not exported.
- **Names** count in Blender's outliner for the object, not for its mesh. Numbers of start points go 1, 2, 3; Blender calls a copy `spawn_1.001`, so rename it.
- **Export.** `File > Export > glTF 2.0`, format `glTF Binary (.glb)`, with `+Y Up` on and mesh compression off, as they are at first.

The map stands on the engine's ground, so if any of it that is seen is lower than 0, all of it, zones too, is raised until nothing is. After a change in Blender, export and import again: the map, its start points and its zones are replaced, and everything else in the level stays. Zones of your own must not lie under the map in the object list, or they go too. What is wrong with a file is said in the status bar; names that were left out are in the console.

A click in the view takes the map only where there is nothing else, and a drag does not move it. A level has the start points as zones called `spawn_1` and so on. In a script:

```lua
local place, rotation = game.pose(game.zone("spawn_1"))
game.spawn("models/crate.glb", place + vector.create(0, 0.5, 0), true, 1, "box", rotation)
```

### Games in Luau

A project with `scripts/main.luau` is a game that needs no Rust. `examples/goal` is one, with a `README.md` that says what to change in it:

```sh
cargo run --release -p arngine -- --play examples/goal
```

`examples/first-person` is another, seen through somebody's eyes: the mouse looks around, W A S D walk, Space jumps and M goes to a map made in Blender. Esc pauses and gives the mouse back.

The script is Luau, a dialect of Lua. `docs/SCRIPT_API.md` says what it can do, and `"actions": {"jump": ["Space"]}` in `project.json` names its keys. A script that is saved while the game runs is taken over at once, and what it keeps in `self.state` goes on. A mistake is told with the file and the line, in the console and in the window, which stays open; a file that does not load leaves the script from before running.

In the editor, `cargo run --release -p arngine -- --project <folder>` opens a project, and its **Play** button (or F1) runs the script on the level as it is on the screen, saved or not. **Stop** (or F1 again) brings the level back as it was, with its undo history and its unsaved changes. A script that is saved while nothing is played is checked at once, and a mistake is told in the status bar.

A script cannot reach files, the network or other programs. That protects well from mistakes and reasonably from a stranger's project, but it is no guarantee: Luau and its binding are large C++ and `unsafe` code.

## Local network play (experiment)

Two players on one local network, each with a car of their own, in the car scene. On one computer, in two terminals:

```powershell
cargo run --release -p slice -- --net-host 127.0.0.1:47000
```

```powershell
cargo run --release -p slice -- --net-join 127.0.0.1:47000
```

On two computers both need the same `slice.exe` and the same files, so make the portable folder (below) and copy it whole; two builds of the same source refuse each other. On the first, whose window then shows the command for the second:

```powershell
.\slice.exe --net-host 47000
```

```powershell
.\slice.exe --net-join <address of the first computer>
```

- **Firewall.** At the first `--net-host 47000` Windows asks whether `slice.exe` may be reached from the network. Allow it for the kind of network that you are in: many home networks are set to "public". Whoever cancels gets a rule that blocks the program and is not asked again; the rule is under "Allow an app through Windows Firewall". The second computer needs no rule. With `127.0.0.1` nothing is asked.
- **Keys.** As in the car scene. `R` restarts for both and works for the host only. `Esc` opens a menu; the game goes on meanwhile. There is no editor.
- **Scene.** `scenes/lan.json`, or the same `--scene <path>` of two cars or more on both sides.
- **Delay.** `--net-delay <ticks>` of the host: from a key to its effect, 2 ticks (33 ms) if not given; 3 or 4 may run smoother over Wi-Fi. The corner of the window shows it beside the measured round trip.

The two computers send each other only what the players hold and compare their state twice a second. If the states differ, both stop, say since when and in what, and write `desync-host.json` or `desync-joiner.json` for `--car --headless-hash --replay <file>`. Nothing is encrypted: use it only on a network that you trust. The plan is in `docs/PLAN_NETWORK.md`.

Tried with release 0.1.2 between a laptop on Wi-Fi and an old PC (GeForce GT 640, Pentium G860) on Ethernet behind the same router: the game worked and the two computers never got out of step.

For a check without players, `--ticks 1000 --scripted` on both sides plays scripts, prints a hash and exits; with `--headless-hash` in place of `--scripted` there is no window. Both must print the hash of one process that has both scripts:

```powershell
cargo run --release -p slice -- --car --scene scenes/lan.json --ticks 1000 --headless-hash --players 2
```

## Portable build (Windows)

```powershell
powershell -ExecutionPolicy Bypass -File tools/package.ps1
```

This builds `arngine`, `slice` and `wreck-minute` with a static C runtime (into `target/package`) and puts them with the files they load into `dist/arngine`. Copy that folder to another Windows computer and run `arngine.exe`; it needs a GPU supported by wgpu and nothing else installed. Running the script again updates the folder: it keeps the levels that you changed there and leaves alone every file that it did not make. The folder also holds the licences, the third-party notices and a `README.txt`. With `-Zip` the script also writes `dist/arngine-<version>-windows-x64.zip` from the build and the committed files.

The 0.1.1 release was tried on an old PC (GeForce GT 640, 4 GB RAM, Pentium G860): it ran at 60 fps, rendered correctly and showed no errors.

## Controls in the car scene

| Action | Keys |
|---|---|
| Drive | W/S or Up/Down (throttle, brake and reverse), A/D or Left/Right (steer), Space (handbrake) |
| Reset | R |
| Camera | drag with a mouse button to orbit, wheel to zoom, C for the chase view |
| Editor | E |
| Mute | M |

The editor keys are listed in `--help`.

In every program on the engine's window, F3 shows statistics in a corner: frame rate and frame times, triangles and draw calls, graphics adapter and backend, resolution and vsync.

## Adding a car

The cars are listed in `assets/car_list.json`. Add an entry with a `name` (a-z, 0-9, `-`, `_`; level files and `--car-type` use it), a `label`, a `model` file of `assets/models/`, a `data` file of `assets/cars/` and a `shape`, one of the built-in shape sets `sedan` and `crossover`:

```json
{ "name": "taxi", "label": "Taxi", "model": "sedan.glb", "data": "taxi.json", "shape": "sedan" }
```

Start the program again: the list is read once, at start (the car data files still hot reload). A list holds 1 to 16 cars, the first is the car of the default scene. If the file is missing or wrong, the program says why and uses the built-in list of the sedan and the crossover. A new body shape still needs code.

## Writing a game

A game implements `engine::Game` and is run by an `engine::Program`: on the engine's own scene of obstacles and zones, which modules can add to; the cars are the module `cars::game::Cars` (`Program::new(title).module(Cars::new())`). It uses only the root of `engine` and `cars::game`. The API is young and will change.

Small complete games are `crates/cars/tests/game.rs` (cars) and `crates/engine/examples/shared/gate_game.rs` (no module). The second runs in a window, and an empty program is in `examples/empty.rs`:

```
cargo run --release -p engine --example empty
cargo run --release -p engine --example gate
```

In both, F1 opens the editor.

The editor is behind the Cargo feature `editor`, on by default. A game that is released turns it off with `default-features = false` for `engine` and `cars`.

### Scripts (in progress)

Games are going to be possible in [Luau](https://luau.org), a dialect of Lua, without Rust (`docs/PLAN_SCRIPTING.md`). So far there is the machine that runs a script, and a program without a window to try it with:

```
cargo run --release -p script --example run_script -- crates/script/examples/scripts/good.luau
```

A script cannot reach files, the network or other programs, and is stopped when it runs for too long or uses too much memory. That protects well from mistakes and reasonably from a stranger's script, but it is no guarantee.

Building `crates/script` compiles C++; on Windows it needs the C++ build tools of Visual Studio, whose linker Rust uses anyway.

## Layout

| Path | Contents |
|---|---|
| `crates/engine` | the engine library: window, input, assets, audio, cameras, world, renderer, levels, editor; it knows no cars |
| `crates/cars` | the cars, a module on top of the engine: simulation, deformation, drawing, car data and the car scene |
| `crates/script` | games in Luau, a dialect of Lua: the machine that runs scripts within limits, and the game whose rules are a script |
| `crates/slice` | the program: arguments and the sphere demo (simulation, physics, renderer) |
| `crates/arngine` | the standalone engine program: the editor on an empty level |
| `assets` | meshes, shaders, the car list, car data and sounds, loaded at run time |
| `scenes` | saved crash scenes of the car scene |
| `docs` | design notes and the development journal |

## Checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features -- -D warnings
cargo test --release
```

## Licence

Copyright 2026 arnecto. Licensed under either the [MIT licence](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option.

The dependencies have their own licences; `tools/third-party-licenses.ps1` lists those of the Windows programs, and the portable build carries the list. Sounds and models are described in `assets/sounds/SOURCES.md` and `assets/models/SOURCES.md`.
