arngine 0.2.0 - Windows x64

A game engine written in Rust, with a car-crash prototype on top of it. It is in early
development.

HOW TO RUN
  Unpack the whole folder to a place you can write to, and keep its files together.
  Nothing needs to be installed; you need a GPU supported by wgpu.

  arngine.exe              the editor, on an empty level
  arngine.exe --project examples\goal
                           the editor on the sample game written in Luau; press Play
  arngine.exe --play examples\goal
                           play the sample game
  arngine.exe --play examples\first-person
                           walk, jump and push crates, seen through somebody's eyes; M
                           goes to the arena, Esc pauses and gives the mouse back
  arngine.exe --play examples\shooter
                           hold an arena against raiders; B switches the bodycam look
  slice.exe --car          the car game
  wreck-minute.exe         knock down every crate with the car in 30 seconds
  slice.exe                the engine demo (10,000 entities)
  slice.exe --net-host 47000
                           the car game for two in a local network; its window says what to
                           start on the other computer, which needs a copy of this folder

  The Examples menu of arngine starts the car game and Wreck minute.
  "arngine.exe --help" and "slice.exe --help" list the options and the editor keys.
  The programs are not signed, so Windows may warn before the first start.

CAR CONTROLS
  W/S or Up/Down       throttle, brake and reverse
  A/D or Left/Right    steer
  Space                handbrake
  R                    reset
  mouse drag / wheel   orbit and zoom;  C  chase view
  F3                   statistics: frame rate, frame time, GPU (every program)
  E editor, M mute     (slice.exe --car)
  F1 editor, Esc pause (wreck-minute.exe)

WHAT THE ENGINE CAN DO
  - Rendering with sun lighting and shadow maps; glTF models; particle effects.
  - A fixed-step, deterministic simulation with rigid-body physics (rapier3d).
  - A car with a permanently deforming body, parts that fall off, glass, debris and paint damage.
  - A scene editor with undo, save and load, and projects (a folder with levels and assets).
  - Sound, and hot reload of shaders, car data and other files.

MAKING A GAME
  Levels are built in the editor. The rules of a game are a script in Luau, a kind of Lua: the
  file scripts/main.luau of a project. Open the project in the editor and press Play. What a
  script can do is in docs\SCRIPT_API.md. Start from examples\goal and its README.md.
  Games in Rust are built with the
  source code; this folder cannot compile them.

LICENCE
  MIT OR Apache-2.0, at your choice: see LICENSE-MIT and LICENSE-APACHE. Copyright 2026 arnecto.
  Third-party code: THIRD-PARTY-LICENSES.txt and RUST-STANDARD-LIBRARY-NOTICES.html.
  Where the models and sounds come from: the SOURCES.md files under assets.
