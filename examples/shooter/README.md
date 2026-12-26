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
| B | the look of a body-worn camera, off and on |
| W A S D or the arrows | walk; with Shift run |
| Space | jump |
| Enter or the button | play again, after you have won or lost |
| Esc | pause: the mouse is yours again; Esc or "Resume" goes on |
| F1 | the editor, and back |

A shot in the head fells a raider at once, three in the body, an arm or a leg do it too. The walls
stop your shots and theirs.

## What you see

- The raiders stand, walk or run by how fast they really go, so that their feet do not slide. One
  who sees you aims from the spine up, also while he walks, and kicks back with each shot.
- One who is shot down falls, and his rifle comes to lie beside him. You and your shots go
  through him, and after a while he is gone.
- You see the arms and the rifle of the soldier, with his recoil and his reload: the magazine
  comes out and a new one goes in.
- Your shadow is that of the whole soldier: he stands where you stand, turns with you, walks and
  runs with your steps, and aims, shoots and reloads when you do.
- You see it through a small camera that you wear: a wide lens, dark corners, noise, less colour, a
  smear while you turn. It sinks and swings with your steps, leans when you walk to the side, jumps
  with each shot and shakes when you are hit; the rifle stays a little behind your turns. The rifle
  is held low in front of you: it comes from below, near the middle, and points to where you aim. B
  shows the plain picture, with the rifle at your shoulder on the right. The camera never lies about your aim: a shot goes to the middle of the picture as
  you see it, so wait for the kick to be over, or aim lower.

All of this is in `scripts/main.luau`: `animate` picks the clips of a raider, `fall` lets him fall,
`step_out` picks those of his legs and of yours, `carry_camera` moves the camera, and `view` puts the
arms where the rifle is right for your eyes. You are two models: arms that are only seen in the
picture, and a soldier at your feet of whom only the shadow is seen (`game.set_seen_in`). The effects
of the picture are the engine's `game.set_screen_effect`.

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
| `local BODYCAM = true` | `false` | the game begins with the plain picture |
| `grain = 0.35,` | `1` | a very noisy camera; the lines around it are the other effects |
| `local BOB = 0.035` | `0` | your steps no longer move the camera up and down |
| `local KICK = 0.9` | `3` | a rifle that is hard to hold |
| `bodycam = { ahead = 0.36, right = 0.05,` | `right = 0.12` | the rifle is held farther to the right; the lines around it are the other holds |

Numbers that begin something, such as `HEALTH`, count from the next start on.

## What it does not do

- There is no clip for a blow with the rifle or for steps to the side: a raider who strikes you
  only makes the sound, and one who goes sideways while he looks at you slides a little.
- One who falls next to a wall can fall partly into it.
- Where a shot hits a raider is a matter of fixed boxes, which do not move with his clips: just
  beside his hips a shot can count although you see nothing there.
- Your shadow aims straight ahead, also when you look up or down, and its legs go on running in a
  jump.
- They find no real way around the buildings. One who is stopped tries a side; one who has not
  seen you for 25 seconds starts again at another place.
- The smear of the bodycam also takes the rifle, which turns with you and would stay sharp in a real
  camera.
- After "Play again" the bodycam is as `BODYCAM` says, whatever B was before.
- The rifle goes into a wall that you stand right in front of, with the bodycam from about a metre on.
- There is no sound of its own for a shot: the sounds are those of the engine's cars.
