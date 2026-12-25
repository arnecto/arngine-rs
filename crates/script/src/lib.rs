//! Games in Luau, a dialect of Lua (`docs/PLAN_SCRIPTING.md`). The engine itself has no Lua.
//!
//! So far this is the safe machine that scripts run in (step L1): what a script cannot reach,
//! its limits of memory and time, how it is lent a context for the length of a step, and its
//! errors with file and line. The list of what a game script can call is in the engine
//! (`engine::calls`); `reference` makes `docs/SCRIPT_API.md` from it.
//!
//! A script cannot reach files, the network, the clock or another program. That protects well
//! from mistakes and reasonably from a stranger's script, but it is no guarantee: Luau is C++,
//! and `mlua`, which binds it, has much `unsafe` code. This crate has none of its own.

#![forbid(unsafe_code)]

mod error;
mod limits;
mod machine;
mod math;
mod reference;
mod sandbox;
mod value;

pub use error::{CallSite, ErrorKind, ScriptError};
pub use limits::Limits;
pub use machine::{Host, Lent, Library, Machine, Script};
pub use reference::reference;
pub use value::{Id, Sort, Value};
