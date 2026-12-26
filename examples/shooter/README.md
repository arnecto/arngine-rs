# Shooter

A small first-person shooter for one player: hold the arena against ten raiders. They come from
several places, walk up to you and shoot when they see you. You have 100 health and a rifle with 30
shots in a magazine. The whole game is one script, `scripts/main.luau`.

From the folder of the repository:

```powershell
cargo run --release -p arngine -- --play examples/shooter
```

| Keys | What they do |
|---|---|
| Mouse | look around; the small cross is where you aim |
| Left button | shoot; hold it to keep shooting |
| R | a new magazine (it takes a moment) |
| W A S D or the arrows | walk; with Shift run |
| Space | jump |
| Enter or the button | play again, after you have won or lost |
| Esc | pause: the mouse is yours again; Esc or "Resume" goes on |
| F1 | the editor, and back |

A shot in the head fells a raider at once, three in the body, an arm or a leg do it too. The walls
stop your shots and theirs.

## Change it

1. Start the game, and go to a text editor with Alt+Tab. The game waits in its pause.
2. Open `examples/shooter/scripts/main.luau`, change a number at the top and save the file.
3. Go back to the game and click "Resume".

| Line | Try | What happens |
|---|---|---|
| `local HEALTH = 100` | `500` | you last much longer |
| `local MAGAZINE = 30` | `100` | you reload less often |
| `local FIRE_DELAY = 0.12` | `0.4` | a slow rifle |
| `local ENEMIES_TO_WIN = 10` | `30` | a longer fight |
| `local AT_ONCE = 3` | `6` | more come at you together |
| `local ENEMY_SPEED = 2.2` | `4` | they run |
| `local ACCURACY = 0.55` | `0.2` | they miss more often |

Numbers that begin something, such as `HEALTH`, count from the next start on.

## What it does not do

- The raiders glide: the engine plays no animations yet. A raider who falls is swapped for a loose
  figure that tips over.
- They find no real way around the buildings. One who is stopped tries a side; one who has not
  seen you for 25 seconds starts again at another place.
- The rifle goes into a wall that you stand right in front of.
- There is no sound of its own for a shot: the sounds are those of the engine's cars.
