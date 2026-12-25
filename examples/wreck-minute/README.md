# Wreck minute

Knock down every crate with the car in 30 seconds. A small game on `engine` and `cars`, written
against their public API.

```powershell
cargo run --release -p wreck-minute
```

## Controls

| Keys | What they do |
|---|---|
| W / S or Up / Down | drive, brake and reverse |
| A / D or Left / Right | steer |
| Space | handbrake |
| R | restart, during a try and after it |
| Esc | pause |
| F1 | editor of the level, and back |

## Rules

- The crates are the movable models of the level. A car is not one.
- A crate is down once it is more than 0.5 m from where it stood or leans more than 35 degrees
  from how it stood. It stays down.
- The 30 seconds start with the first input of the driver. All down in time wins; else the
  try is lost. After either the car stands on its handbrake.

## Editing the level

The level is `examples/wreck-minute/levels/wreck-minute.json`.

1. Start the game and press F1.
2. Edit. Select a crate with a left click; drag it or use the gizmo; Ctrl+D duplicates it
   (the easiest way to get another crate); Delete removes it; Ctrl+Z undoes. A crate added
   from the asset browser (`models/crate.glb`) is `Still` at first: set `Motion` to `Movable`
   in the inspector, or it does not count.
3. Press Ctrl+S. It saves over the file above (the editor's message calls the folder
   `scenes`, but it is the game's `levels`).
4. Press F1 to go back, then R, so that the game starts the edited level and counts again.

Every movable model counts, wherever it is. The game uses no zones; the editor can add, see,
resize and rename them (Add menu, "Zone") for a level or a game that wants one.

## Checks

`cargo test --release -p wreck-minute` plays the rules without a window.
`--frames <n>` draws n frames and ends, `--shot <file.bmp> <tick>` saves a picture without UI,
`--demo` lets the game drive the car itself.

## What the engine lacks

Found while making this game. What the engine has added since is not listed.

| Needed | Done instead | Engine addition that would solve it |
|---|---|---|
| A scripted or recorded drive in a window, for checks and pictures with the UI | A `--demo` driver inside the game; `--shot` has no UI | Input fed to a windowed run, and a screenshot with UI |
| To hear that the editor changed the level | The player presses R after editing | A restart or a call when the editor closes after a change |
| Sounds of the car (engine, tyres, hits) | The game is silent: the binding of sounds is in `slice` | Move `sound_binding` into `cars` (part of step 10 of `PLAN_ENGINE_SPLIT.md`) |
| A car that is not damaged, or is repaired, within a try | Damage stays and costs engine power | A switch for damage, or `repair(car)` in `cars::game` |
| Text in the UI without keeping strings | Strings are cached and written when they change | `Panel::text` that takes `format_args!` |
| A level and assets found beside a shipped executable | Paths are those of the repository, fixed at build time | Folders relative to the executable in `Program` |
| New crates that are movable from the start | Duplicate an existing one | A default per model, or a "crate" preset in the Add menu |
