//! `docs/SCRIPT_API.md`, made from the engine's list of calls, so that the page cannot say
//! something else than the engine does. A test compares them and writes the page anew.

use std::fmt::Write;

use engine::calls::{Call, Kind, RUST_ONLY, Run, TOPICS};

/// What the page says before the calls.
const HEAD: &str = r#"# What a script can call

This page is made from the list of calls of the engine (`crates/engine/src/game/calls.rs`). Do not edit it by hand: `UPDATE_SCRIPT_API=1 cargo test -p script` writes it anew, and a test fails while it is out of date.

**No script can call these yet.** The list is step L2 of `docs/PLAN_SCRIPTING.md`; running a script as a game is step L3.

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
