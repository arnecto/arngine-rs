# First person

Walk through somebody's eyes: look around with the mouse, run, jump, go up steps and slopes, and
push crates, with your body or by aiming at them. It shows the camera, the mouse and the walking
character of the engine and has no goal. The whole game is one script, `scripts/main.luau`.

In a release folder: `.\arngine.exe --play examples\first-person` to play, `.\arngine.exe --project
examples\first-person` to edit. From the folder of the repository:

```powershell
cargo run --release -p arngine -- --play examples/first-person
```

| Keys | What they do |
|---|---|
| Mouse | look around; the small cross is where you aim |
| W A S D or the arrows | walk; with Shift run |
| Space | jump |
| M | the other level: the yard or the arena |
| Left button | push what you aim at |
| Right button | a new crate where you aim |
| R | start again |
| Esc | pause: **the mouse is yours again**; Esc or "Resume" goes on |
| F1 | the editor, and back |

Walls stop you. You walk up steps of 35 cm and slopes of 45 degrees, stairs too; higher things
take a jump, which is 1.1 m high. A crate that you walk against goes along; a stack of
them is harder to move.

## The levels

- `yard` is a flat place with walls, pillars and a stack of crates.
- `arena` is a map made in Blender, `assets/models/arena.glb`: two houses with stairs to their
  roofs, containers and barriers. You begin at its start point `spawn_1`.

To walk in a map of your own, open the project in the editor (`--project`), empty the level
(Backspace), choose "Import map (.glb)..." in the Project menu and press Play. To keep it, save it
under a new name, for example `mine`, and put that name in place of `"arena"` in `LEVELS` at the top
of the script. An empty called `spawn_1` in the map says where you begin; without one it is 8 m from
the middle.

## The mouse

While the game runs, the cursor is hidden and the mouse only turns the view. It is yours again at
once when you press Esc, open the editor (F1), press Stop in the editor, or go to another window
(Alt+Tab or the Windows key), which also pauses the game.

## Change it

1. Start the game, and go to a text editor with Alt+Tab. The game waits in its pause.
2. Open `examples/first-person/scripts/main.luau`, change a number at the top and save the file.
3. Go back to the game and click "Resume".

| Line | Try | What happens |
|---|---|---|
| `local SPEED = 4` | `8` | you walk faster |
| `local JUMP = 1.1` | `3` | you jump onto a roof |
| `local SENSITIVITY = 3` | `6` | the view turns twice as far |
| `local FOV = 70` | `30` | everything is nearer, as through a telescope |
| `local PUSH = 1500` | `6000` | the crates fly away |

`examples/goal/README.md` says what a mistake in a script looks like, and `docs/SCRIPT_API.md` all
that a script can do: this one uses `spawn_character`, `walk`, `jump`, `look`, `capture_mouse`,
`set_camera`, `direction` and `ray`.
