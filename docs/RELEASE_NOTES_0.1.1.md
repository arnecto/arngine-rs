# arngine 0.1.1

A small update of 0.1.0.

## New

- `F3` shows a statistics overlay in every program: frame rate, average and worst frame time, triangles and draw calls, graphics adapter and backend, resolution and vsync. A game can turn it off in code.
- The console prints the graphics adapter and backend at startup.

## Tested hardware

Tried on an old PC (GeForce GT 640, 4 GB RAM, Pentium G860): it ran at 60 fps, rendered correctly and showed no errors.

## Still limited

As in 0.1.0: Windows x64 only; game logic in Rust only, no scripting; the programs are not signed, so Windows may warn before running them; the API for games is young and will change.

## Licence

MIT OR Apache-2.0. Third-party notices are in the zip.
