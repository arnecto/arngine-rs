//! Games in Luau, a dialect of Lua (`docs/PLAN_SCRIPTING.md`). The engine itself has no Lua.
//!
//! `ScriptGame` is a game whose rules are a script; `Program` runs it as one in Rust. Below it
//! is `Machine`, the safe machine that scripts run in: what a script cannot reach, its limits
//! of memory and time, how it is lent a context for the length of a step, and its errors with
//! file and line. The list of what a game script can call is in the engine (`engine::calls`);
//! `reference` makes `docs/SCRIPT_API.md` from it.
//!
//! A script cannot reach files, the network, the clock or another program. That protects well
//! from mistakes and reasonably from a stranger's script, but it is no guarantee: Luau is C++,
//! and `mlua`, which binds it, has much `unsafe` code. This crate has none of its own.

#![forbid(unsafe_code)]

mod error;
mod files;
mod game;
mod handlers;
mod limits;
mod machine;
mod math;
mod memory;
mod reference;
mod sandbox;
mod value;

/// What passes between a script and Rust.
pub use engine::calls::{CallValue, Sort};
pub use error::{CallSite, ErrorKind, ScriptError};
pub use game::ScriptGame;
pub use limits::Limits;
pub use machine::{Find, Function, Host, Lent, Library, Machine, Script};
pub use reference::reference;
