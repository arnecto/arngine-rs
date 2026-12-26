//! The world of a script: the libraries of Luau without what reaches out of it or differs
//! from run to run.

use mlua::chunk::Compiler;
use mlua::{Lua, StdLib, Table};

use crate::math;

/// The globals that stay. What a newer Luau or `mlua` may add is not among them, so it is
/// removed until somebody has looked at it.
///
/// Gone are, by this: `require` of `mlua`, which reads any file (the machine puts its own in
/// its place); `loadstring`; `os`;
/// `getfenv` and `setfenv`, which reach the variables of other functions and slow everything
/// down; `newproxy`; `collectgarbage` and `gcinfo`, whose numbers differ from run to run.
const GLOBALS: [&str; 30] = [
    "_G",
    "_VERSION",
    "assert",
    "bit32",
    "buffer",
    "coroutine",
    "debug",
    "error",
    "getmetatable",
    "ipairs",
    "math",
    "next",
    "pairs",
    "pcall",
    "print",
    "rawequal",
    "rawget",
    "rawlen",
    "rawset",
    "select",
    "setmetatable",
    "string",
    "table",
    "tonumber",
    "tostring",
    "type",
    "typeof",
    "utf8",
    "vector",
    "xpcall",
];

/// Functions of `math` that are gone: Luau seeds them with the time.
const RANDOM: [&str; 2] = ["random", "randomseed"];

/// `os` is not even loaded.
pub(crate) fn libraries() -> StdLib {
    StdLib::COROUTINE
        | StdLib::TABLE
        | StdLib::STRING
        | StdLib::UTF8
        | StdLib::BIT
        | StdLib::MATH
        | StdLib::BUFFER
        | StdLib::VECTOR
        | StdLib::DEBUG
}

/// Takes away what a script must not have. `globals` can still be written to.
pub(crate) fn clean(lua: &Lua, globals: &Table) -> mlua::Result<()> {
    let mut gone = Vec::new();
    for pair in globals.pairs::<String, mlua::Value>() {
        let (name, _) = pair?;
        if !GLOBALS.contains(&name.as_str()) {
            gone.push(name);
        }
    }
    for name in gone {
        globals.raw_set(name, mlua::Nil)?;
    }
    let math: Table = globals.raw_get("math")?;
    for name in RANDOM {
        math.raw_set(name, mlua::Nil)?;
    }
    math::replace(lua, &math, &globals.raw_get("vector")?)
}

/// The compiler of scripts. It has to take `math` for something that may change: else it uses
/// functions of its own for it, and those that `math::replace` puts there are passed over
/// without a word. To forbid it only those (`set_disabled_builtins`) is not enough: that is
/// forgotten in a file with a global variable that is called, for example, `sin`.
pub(crate) fn compiler() -> Compiler {
    Compiler::new().set_mutable_globals(["math"])
}
