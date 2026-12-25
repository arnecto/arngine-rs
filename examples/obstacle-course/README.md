# Obstacle course

Drive from the start to the finish against the clock, through the checkpoints in their order.
The second small game on `engine` and `cars`, written against their public API.

```powershell
cargo run --release -p obstacle-course
```

## Controls

| Keys | What they do |
|---|---|
| W / S or Up / Down | drive, brake and reverse |
| A / D or Left / Right | steer |
| Space | handbrake |
| R | restart, during a run and after it |
| Esc | pause |
| F1 | editor of the level, and back |

## The course and its rules

- Through the first crates, a slalom of three pillar gates, past checkpoint 1, round the end of
  the middle wall, through the narrow passage (checkpoint 2), past the second crates to the
  finish. The ramp beside the way is optional.
- A green light stands where the car has to go next. A later checkpoint or the finish does not
  count before the ones ahead of it.
- The clock starts with the first throttle or steering input and stops at the finish.
- The best time is kept in `save.json` in `%APPDATA%\arngine\Obstacle course` (elsewhere
  `~/.local/share/arngine/Obstacle course`). A broken file is reported and kept under another
  name. It stays when the level is edited: delete the file to forget it.

## Editing the level

The level is `examples/obstacle-course/levels/obstacle-course.json`. Press F1, edit, save with
Ctrl+S, press F1 to go back and R to start the edited level. The crates are movable models;
walls, pillars and the ramp are obstacles (a level holds at most 32; this one has 29).

The course is made of the car and of zones: `checkpoint 1`, `checkpoint 2` and so on, as many as
there are without a gap, and `finish`. `--demo` follows a route written for the shipped level
and may get stuck in an edited one.

## Checks

`cargo test --release -p obstacle-course` plays the game without a window.
`--frames <n>` draws n frames and ends, `--shot <file.bmp> <tick>` saves a picture without UI,
`--demo` lets the game drive the car itself; its best time is kept apart, in the temporary
folder.

## What the engine lacks

Found while making this game. See also the list of `wreck-minute`.

| Needed | Done instead | Engine addition that would solve it |
|---|---|---|
| Seeing checkpoints and the finish | A particle emitter at the next one | Drawn zones or markers (arches, flags, ground paint) that a game switches on |
| The size of a zone, to mark its edges | One light at its middle | `Tick::zone_bounds(id)` |
| A wider choice of static shapes: walls of any length, cones, gates | Fixed wall, pillar and ramp sizes | A size for obstacles, or a static box with a size in the level |
| More than 32 obstacles for a longer course | The course is kept short | A higher limit |
| To know that the car rolled over or is stuck | The player presses R | `car_is_upright` in `cars::game`, and a way to set a car back to the last checkpoint |
| A route for a demo driver from the level | The route is written in the code | Named points or paths in a level |
