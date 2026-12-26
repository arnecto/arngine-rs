# arngine 0.2.0

A test build. The first one in which a game can be made without Rust: build the level in the editor, write its rules in Luau, press Play.

## New

- Games in Luau (a kind of Lua). The script is `scripts\main.luau` of a project. Saving it changes the running game.
- **Play** and **Stop** in the editor. Stop brings back the level as it was before Play.
- A sample game, `examples\goal`, and the list of what a script can call, `docs\SCRIPT_API.md`.
- Import of a map made in Blender (one `.glb` with start points, zones and collision meshes), from the Project menu.

## Start

Unpack the zip and run, in its folder:

    .\arngine.exe --project examples\goal

## Known limits

- Windows x64 only; the programs are not signed, so Windows may warn before running them.
- No first-person camera, character movement or skeletal animation yet.
- Scripts run without asking. A project from someone else is kept in a sandbox, which protects against mistakes and is no guarantee against a hostile project.
- The car game cannot be scripted yet.
- The editor does not warn about unsaved changes when the window is closed.

## Licence

MIT OR Apache-2.0. Third-party notices are in the zip.
