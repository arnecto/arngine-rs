# arngine 0.1.0

The first release: a game engine written in Rust, with a car-crash prototype on top of it. It is in early development.

## What is in it

- `arngine`: the scene editor, opened on an empty level. It saves and loads levels, has projects (a folder with its own levels, models, sounds and effects) and an `Examples` menu.
- `slice --car`: the car-crash prototype, with two cars, a permanently deforming body, parts that fall off, cracking glass, debris, paint damage and sounds. Without `--car`, `slice` runs the engine demo (10,000 entities).
- `wreck-minute`: a small game written on the engine's public API.
- Sun lighting and shadow maps, glTF models, particle effects, rigid-body physics (rapier3d), a deterministic simulation, and hot reload of shaders and car data.

Unpack the zip and run `arngine.exe`. It needs a GPU supported by wgpu; nothing else has to be installed.

## Known limits

- Windows x64 only in this release.
- Not tried on another computer than the one it was built on.
- Game logic is written in Rust only and needs the source code and a Rust toolchain. There is no scripting.
- The programs are not signed, so Windows may warn before running them.
- The API for games is young and will change.

## Licence

MIT OR Apache-2.0. Third-party notices are in the zip.
