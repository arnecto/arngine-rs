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

Two models of the wheels and tyres can be compared: `--wheel-model own` (the engine's own, with wheels that lock and spin and slides that can be caught, the default) or `--wheel-model library` (the physics library's). It overrides `wheel_model` in `assets/cars/*.json`:

```sh
cargo run --release -p slice -- --car --wheel-model library
```

All options: `cargo run --release -p slice -- --help`.

## Controls in the car scene

| Action | Keys |
|---|---|
| Drive | W/S or Up/Down (throttle, brake and reverse), A/D or Left/Right (steer), Space (handbrake) |
| Reset | R |
| Camera | drag with a mouse button to orbit, wheel to zoom, C for the chase view |
| Editor | E |
| Mute | M |

The editor keys are listed in `--help`.

## Layout

| Path | Contents |
|---|---|
| `crates/engine` | the engine library: window, renderer, assets, simulation, scene |
| `crates/slice` | the program: arguments and main loop |
| `assets` | meshes, shaders, car data and sounds, loaded at run time |
| `scenes` | saved crash scenes |
| `docs` | design notes and the development journal |

## Checks

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --release
```
