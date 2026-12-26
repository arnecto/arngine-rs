# First person

See the yard through somebody's eyes: look around with the mouse, move, and push the crates that
you aim at. It shows the camera and the mouse of the engine and has no goal. The whole game is
one script, `scripts/main.luau`.

In a release folder: `.\arngine.exe --play examples\first-person` to play, `.\arngine.exe --project
examples\first-person` to edit. From the folder of the repository:

```powershell
cargo run --release -p arngine -- --play examples/first-person
```

| Keys | What they do |
|---|---|
| Mouse | look around; the small cross is where you aim |
| W A S D or the arrows | move; with Shift faster |
| Space / Ctrl | up / down |
| Left button | push what you aim at |
| Right button | a new crate where you aim |
| R | start again |
| Esc | pause: **the mouse is yours again**; Esc or "Resume" goes on |
| F1 | the editor, and back |

You go through walls and crates: walking on the ground, against things, is a later step of the
engine.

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
| `local SENSITIVITY = 1` | `0.5` | the view turns half as far |
| `local FOV = 70` | `30` | everything is nearer, as through a telescope |
| `local PUSH = 1500` | `6000` | the crates fly away |
| `local SPEED = 5` | `15` | you move faster |

`examples/goal/README.md` says what a mistake in a script looks like, and `docs/SCRIPT_API.md` all
that a script can do: this one uses `look`, `capture_mouse`, `set_camera`, `direction` and `ray`.
