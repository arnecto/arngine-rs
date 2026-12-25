# Obstacle course

Drive from the start to the finish against the clock, through the checkpoints in their order,
on three levels of rising difficulty.
The second small game on `engine` and `cars`, written against their public API.

```powershell
cargo run --release -p obstacle-course
```

## Controls

| Keys | What they do |
|---|---|
| W / S or Up / Down | drive, brake and reverse; in the menu: choose a level |
| A / D or Left / Right | steer |
| Space | handbrake |
| Enter, or 1 / 2 / 3 | in the menu: open the chosen level, or the level of that number |
| R | restart, during a run and after it |
| N | after the finish: the next level |
| M | after the finish and in the pause menu: back to the menu of levels |
| Esc | pause and resume |
| F1 | editor of the running level, and back |

Every button of the menus can also be clicked.

## The levels and the rules

All levels are open from the start.

1. **Crates and pillars**: through the first crates, a slalom of three pillar gates, past
   checkpoint 1, round the end of the middle wall, through the narrow passage (checkpoint 2),
   past the second crates to the finish. The ramp beside the way is optional.
2. **Zigzag**: a long hall with three walls that leave a gap in turn on either side, a
   checkpoint in each gap, and a gate of thin posts between the walls.
3. **Spiral**: round the outer corridor past pillars on alternating sides, through the gap
   into the middle, between two more gates to the finish.

- A green light stands where the car has to go next. A later checkpoint or the finish does not
  count before the ones ahead of it.
- The clock starts with the first throttle or steering input and stops at the finish.
- Each level keeps its five best times in `save.json` in `%APPDATA%\arngine\Obstacle course`
  (elsewhere `~/.local/share/arngine/Obstacle course`), as the value `times.<level>`. The one
  best time of the earlier version (`best`) counts as a time of the first level. A broken file
  is reported and kept under another name. Times stay when a level is edited: delete the file to
  forget them.

## Editing a level

The levels are in `examples/obstacle-course/levels`: `obstacle-course.json`, `zigzag.json` and
`spiral.json`. Open one in the game, press F1, edit, save with Ctrl+S, press F1 to go back and
R to start the edited level. The crates are movable models; walls, pillars, barriers and the
ramp are obstacles (a level holds at most 32; these have 29, 24 and 28). Do not load another
level with the editor's file panel: the game would keep the times under the level it had open.

A course is made of the car and of zones: `checkpoint 1`, `checkpoint 2` and so on, as many as
there are without a gap, and `finish`. `--demo` follows a route written for each shipped level
and may get stuck in an edited one.

## Checks

`cargo test --release -p obstacle-course` plays the game without a window.
`--level <1-3 or file name>` starts on a level without the menu, `--frames <n>` draws n frames
and ends, `--shot <file.bmp> <tick>` saves a picture without UI, `--demo` lets the game drive
the car itself (on the first level unless `--level` says another); its times are kept apart, in
the temporary folder.

## What the engine lacks

Found while making this game. See also the list of `wreck-minute`.

| Needed | Done instead | Engine addition that would solve it |
|---|---|---|
| Menus: a screen of levels, a choice moved by keys | The game keeps a menu state of its own and draws it as one panel of buttons and lines; the marked button is written with `>` | Menu widgets with a focus that keys and a gamepad move, and tables |
| Text in columns | The times are written in one line, or one below the other | A table in `Panel` |
| To know which level is loaded, and whether loading it failed | The game remembers what it asked for with `change_level`; a `start` that does not follow means failure. A level loaded with the editor's file panel is not noticed | `Tick::level_name()` and an event for a level that could not be loaded |
| Seeing checkpoints and the finish | A particle emitter at the next one | Drawn zones or markers (arches, flags, ground paint) that a game switches on |
| The size of a zone, to mark its edges | One light at its middle | `Tick::zone_bounds(id)` |
| A wider choice of static shapes: walls of any length, cones, gates | Fixed wall, pillar and ramp sizes | A size for obstacles, or a static box with a size in the level |
| More than 32 obstacles for a longer course | The course is kept short | A higher limit |
| To know that the car rolled over or is stuck | The player presses R | `car_is_upright` in `cars::game`, and a way to set a car back to the last checkpoint |
| A route for a demo driver from the level | The routes are written in the code | Named points or paths in a level |
