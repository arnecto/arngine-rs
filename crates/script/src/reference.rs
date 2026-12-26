//! `docs/SCRIPT_API.md`, made from the engine's list of calls, so that the page cannot say
//! something else than the engine does. A test compares them and writes the page anew.

use std::fmt::Write;

use engine::calls::{Call, Kind, RUST_ONLY, Run, TOPICS};

use crate::handlers::HANDLERS;

/// What the page says before the calls.
const HEAD: &str = r#"# What a script can call

This page is made from the list of calls of the engine (`crates/engine/src/game/calls.rs`). Do not edit it by hand: `UPDATE_SCRIPT_API=1 cargo test -p script` writes it anew, and a test fails while it is out of date.

A script is the file `scripts/main.luau` of a project, and `arngine --play <folder of the project>` runs it. `examples/goal` is a small game to begin with. The language is Luau, a dialect of Lua (<https://luau.org>).

## A script

The file returns a table with the functions that the engine calls, the handlers:

```lua
local Main = {}

function Main:start()
    self.state.crate = game.object("model 1")
end

function Main:tick()
    if game.pressed("jump") then
        game.apply_impulse(self.state.crate, vector.create(0, 300, 0))
    end
end

function Main:ui()
    ui.panel("top", function() ui.text(`Time: {game.time()}`) end)
end

return Main
```

- `self.state` is a table for what the script has to remember. It is empty at `start`.
- A script that is saved while the game runs is taken over at once, also in the pause. The new one gets what is in `self.state`: numbers, texts, booleans, vectors, ids and tables of them. Everything else is as in the new file: `local` variables, other fields of `self`, and functions and metatables that were in `self.state`. `start` is not called again; to begin anew, restart the level.
- A saved file that does not load leaves the script from before running.
- `require("parts/score")` runs the file `scripts/parts/score.luau` and gives what it returns, for example a table of functions. A file runs once, however many require it. Write it at the top of a file: it works only while files are loaded, and only for files in `scripts`, in exactly the letters of their names.
- The keys of an action such as `jump` are in `project.json`: `"actions": {"jump": ["Space"]}`. The keys are `A` to `Z`, `0` to `9`, `Up`, `Down`, `Left`, `Right`, `Space`, `Enter`, `Tab`, `Backspace`, `Shift` and `Ctrl`, and the mouse buttons `MouseLeft`, `MouseRight` and `MouseMiddle`. An action with an empty list is for a button.
- For a view through somebody's eyes, `start` calls `game.capture_mouse(true)`, and `tick` turns the view by `game.look()` and calls `game.set_camera`. Esc always gives the mouse back. `examples/first-person` is a small game of this sort.
- For somebody who walks, `start` calls `game.spawn_character(position)`, and `tick` says with `game.walk(character, velocity)` where to go. Floors, walls, steps, slopes and falling are the engine's.
- A model with bones plays the clips of its file: `game.play_animation(character, "walk")`. One whole soldier who walks, reloads and shoots is `crates/script/examples/scripts/soldier.luau`.
- `print(...)` writes a line to the console.
- An error stops the script until its file is saved again or the level restarts; the console has the file, the line and the reason. The game itself goes on. Of what happens meanwhile the script hears only that its timers and its clips are done.
- All scripts together have 64 MB of memory, and one second for a step. The console warns, once in a level, if they take more than 4 ms of each step.

## How to read it

- `game.name(a, b?)` is a call. An argument or result with `?` can be left out or be nothing.
- `number`, `boolean` and `text` are those of Lua. A `vector` is Luau's own, made with `vector.create(x, y, z)`. Distances are in metres, and y is up.
- An `object` (a zone is one too), `timer`, `sound` or `emitter` is an id: a plain value that can be compared and be the key of a table, and that only the engine makes.
- Several results come beside each other: `local position, rotation = game.pose(crate)`.
- A **question** can be asked everywhere. A **command** changes something and is refused while a script shows its panels (`ui`).
- A wrong argument is an error of the script.

## The same run twice

The game goes in fixed steps of 1/60 s, and the same input gives the same run. For that:

- There is no clock and no `math.random`: use `game.time()` and `game.random()`.
- Write `math.pow(x, y)`, not `x ^ y`, unless `y` is 2, 3 or 0.5 written as a number: the operator may differ between Windows and Linux in the last bit.
- `pairs` over keys that are tables or functions goes in the order of their addresses, which differs from run to run. Keys that are ids, numbers or texts are safe. What `tostring` says of a table or a function is not safe either: it shows the address.
- What a table with weak keys or values still holds differs from run to run.
"#;

fn signature(call: &Call) -> String {
    let takes: Vec<_> = call
        .takes
        .iter()
        .map(|param| {
            let may = if param.default.is_some() { "?" } else { "" };
            format!("{}{may}: {}", param.name, param.kind.name())
        })
        .collect();
    let mut line = format!("{}.{}({})", call.table(), call.name, takes.join(", "));
    if !call.gives.is_empty() {
        let gives: Vec<_> = call.gives.iter().map(|&kind: &Kind| kind.name()).collect();
        let _ = write!(line, " -> {}", gives.join(", "));
    }
    line
}

/// The text of the page.
pub fn reference() -> String {
    let mut page = String::from(HEAD);
    page.push_str("\n## Handlers\n\n");
    page.push_str("The engine calls them in this order. All can be left out.\n");
    for handler in HANDLERS {
        let takes: Vec<_> = handler
            .takes
            .iter()
            .map(|(name, kind)| format!("{name}: {}", kind.name()))
            .collect();
        let _ = write!(
            page,
            "\n### `{}`\n\n```\nfunction Main:{}({})\n```\n\n{}\n",
            handler.name,
            handler.name,
            takes.join(", "),
            handler.help
        );
    }
    for topic in TOPICS {
        let _ = write!(page, "\n## {}\n", topic.title);
        for call in topic.calls {
            let sort = match call.run {
                Run::Ask(_) => "Question",
                Run::Do(_) => "Command",
                Run::Show(_) | Run::Panel(_) => "For `ui`",
            };
            let _ = write!(page, "\n### `{}.{}`\n\n", call.table(), call.name);
            let _ = write!(page, "```\n{}\n```\n\n", signature(call));
            let _ = writeln!(page, "{sort}. {}", call.help);
            let left_out: Vec<_> = call
                .takes
                .iter()
                .filter_map(|p| p.default.map(|d| format!("- `{}`: {d}", p.name)))
                .collect();
            if !left_out.is_empty() {
                let _ = write!(page, "\nLeft out:\n\n{}\n", left_out.join("\n"));
            }
        }
    }
    page.push_str("\n## What games in Rust have and scripts do not\n\n");
    for (name, why) in RUST_ONLY {
        let _ = writeln!(page, "- `{name}`: {why}.");
    }
    page
}
