# Goal

Drive the orange crate and push the three wooden ones into the green light between the two
pillars, before the time is up. The whole game is one script, `scripts/main.luau`; no Rust is
needed to change it.

In a release folder: `.\arngine.exe --play examples\goal` to play, `.\arngine.exe --project
examples\goal` to edit. From the folder of the repository:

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

1. Start the game and leave its window open.
2. Open `examples/goal/scripts/main.luau` in a text editor. Notepad will do.
3. Change a number at the top and save the file (Ctrl+S). The game changes at once:

| Line | Try | What happens |
|---|---|---|
| `local SPEED = 8` | `14` | you drive faster |
| `local TURN = 130` | `60` | you turn slowly |
| `local KICK = 0` | `2000` | a wooden crate jumps away when you touch it |
| `local TIME = 60` | `20` | you have less time, from the next start on (press R) |

The crates stay where they are, and so do the count of crates and the time: what the script
keeps in `self.state` goes on in the new one. The clock was started with the old `TIME`, so
that number alone waits for R.

The texts are in the same file, in `Main:win`, `Main:timer` and `Main:ui`: change
`Crates left:`, for example. It works while the game is paused or the editor (F1) is open, too;
the editor shows a mistake in its status bar. The keys are in `project.json`, which is read when
the game starts. All that a script can do is in `docs/SCRIPT_API.md`.

## When something is wrong

The window stays open, and a panel at the bottom and the console say where the mistake is:

```
error: main.luau:9: Expected identifier when parsing expression, got 'local'; the script from before goes on
```

`main.luau:9` is line 9 of the file. The mistake is there or just before it. The game goes on
as it was before you saved. Correct the file and save it again, and the panel is gone.

Some mistakes show only when the line runs, for example a name that is written wrongly
(`SPED` for `SPEED`). Then the script stops, so the crate does not obey you, but the crates
still fall and roll. Correct the file and save it, and the script goes on with its count and
its time.

If nothing helps, `git checkout examples/goal` brings back the files as they were.

## Move the crates

In the game press F1, drag a crate or the zone `goal`, and press F1 again: the game begins anew
with the level as it is now. Ctrl+S in the editor saves the level. The script counts whatever
wooden crates there are; `model 1` is the orange one.

Or build and try in turn, in the editor of the project:

```powershell
cargo run --release -p arngine -- --project examples/goal
```

**Play** (or F1) begins the game on the level that you see, saved or not. **Stop** at the top (or
F1) brings back the level as it was before Play, whatever the game did to it.
