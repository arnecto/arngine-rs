# Goal

Drive the orange crate and push the three wooden ones into the green light between the two
pillars, before the time is up. The whole game is one script, `scripts/main.luau`; no Rust is
needed to change it.

From the folder of the repository:

```powershell
cargo run --release -p arngine -- --play examples/goal
```

| Keys | What they do |
|---|---|
| W / S or Up / Down | forward and back |
| A / D or Left / Right | turn |
| R, or the button "Again" | start again |
| Esc | pause |

The mouse turns the picture while a button is held, and the wheel zooms.

## Change it

1. Close the game.
2. Open `examples/goal/scripts/main.luau` in a text editor. Notepad will do.
3. Change a number at the top and save the file:

| Line | Try | What happens |
|---|---|---|
| `local TIME = 60` | `20` | you have less time |
| `local SPEED = 8` | `14` | you drive faster |
| `local TURN = 130` | `60` | you turn slowly |
| `local KICK = 0` | `2000` | a wooden crate jumps away when you touch it |

4. Start the game with the same command. (R alone is not enough: the file is read when the
   game starts.)

The texts are in the same file, in `Main:win`, `Main:timer` and `Main:ui`: change
`"You won!"`, for example. The keys are in `project.json`. All that a script can do is in
`docs/SCRIPT_API.md`.

## When something is wrong

The window stays open, and a panel at the bottom and the console say where the mistake is:

```
error: main.luau:9: Expected identifier when parsing expression, got 'local'
```

`main.luau:9` is line 9 of the file. The mistake is there or just before it. Correct it, save
the file and start the game again. If nothing helps, `git checkout examples/goal` brings back
the files as they were.

## Move the crates

In the game press F1, drag a crate or the zone `goal`, press Ctrl+S to save the level, press
F1 again, then R. The script counts whatever wooden crates there are; `model 1` is the orange
one.
