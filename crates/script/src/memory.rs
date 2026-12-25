//! What a script remembers in `self.state`, taken from one machine to another when its file was
//! saved. Machines share nothing, so all of it is copied.

use std::collections::HashMap;
use std::ffi::c_void;
use std::fmt;

use mlua::{Lua, Table, Value};

use crate::error::one_line;

/// `mlua` has a place for each table that Rust holds, and not without end.
const MAX_TABLES: usize = 100_000;

/// So many of the things left behind are named.
const NAMED: usize = 5;
const MAX_KEY: usize = 40;

/// What was not copied, because only plain values and tables of them are.
#[derive(Debug, Default)]
pub(crate) struct LeftBehind {
    named: Vec<String>,
    more: usize,
}

impl LeftBehind {
    pub fn is_empty(&self) -> bool {
        self.named.is_empty()
    }

    fn add(&mut self, path: &str, what: &str) {
        if self.named.len() == NAMED {
            self.more += 1;
        } else {
            self.named.push(format!("{path} ({what})"));
        }
    }
}

impl fmt::Display for LeftBehind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.named.join(", "))?;
        match self.more {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

/// Copies the field `state` of a table of handlers into that of another, which belongs to
/// `lua`. What the new one has in it by itself stays where the old one has nothing.
pub(crate) fn carry(lua: &Lua, from: &Table, to: &Table) -> mlua::Result<LeftBehind> {
    let mut copy = Copy {
        lua,
        made: HashMap::new(),
        open: Vec::new(),
        frozen: Vec::new(),
        left_behind: LeftBehind::default(),
    };
    let path = "state";
    match (from.raw_get(path)?, to.raw_get(path)?) {
        (Value::Nil, _) => {}
        (Value::Table(old), Value::Table(new)) => {
            copy.made.insert(old.to_pointer(), new.clone());
            copy.open.push((old, new, path.to_string()));
        }
        (old, _) => {
            if let Some(new) = copy.value(old, || path.to_string())? {
                to.raw_set(path, new)?;
            }
        }
    }
    copy.fill()?;
    Ok(copy.left_behind)
}

struct Copy<'a> {
    lua: &'a Lua,
    /// The new table of each old one, so that one that is in two places, or in itself, stays
    /// one.
    made: HashMap<*const c_void, Table>,
    /// The tables that are still to be filled, old and new, and where they are.
    open: Vec<(Table, Table, String)>,
    frozen: Vec<Table>,
    left_behind: LeftBehind,
}

impl Copy<'_> {
    /// The value for the new machine; `None` for one that is left behind.
    fn value(&mut self, value: Value, path: impl Fn() -> String) -> mlua::Result<Option<Value>> {
        let what = value.type_name();
        Ok(Some(match value {
            // All light userdata of scripts are ids of the engine.
            Value::Nil
            | Value::Boolean(_)
            | Value::Integer(_)
            | Value::Number(_)
            | Value::Vector(_)
            | Value::LightUserData(_) => value,
            Value::String(text) => Value::String(self.lua.create_string(text.as_bytes())?),
            Value::Table(old) => {
                let pointer = old.to_pointer();
                if let Some(new) = self.made.get(&pointer) {
                    return Ok(Some(Value::Table(new.clone())));
                }
                if self.made.len() == MAX_TABLES {
                    let text = format!("more than {MAX_TABLES} tables");
                    return Err(mlua::Error::runtime(text));
                }
                let new = self.lua.create_table_with_capacity(old.raw_len(), 0)?;
                let path = path();
                if old.has_metatable() {
                    self.left_behind.add(&path, "its metatable");
                }
                if old.is_readonly() {
                    self.frozen.push(new.clone());
                }
                self.made.insert(pointer, new.clone());
                self.open.push((old, new.clone(), path));
                Value::Table(new)
            }
            _ => {
                self.left_behind.add(&path(), &format!("a {what}"));
                return Ok(None);
            }
        }))
    }

    fn fill(&mut self) -> mlua::Result<()> {
        // Not by a function that calls itself: the script says how deep it goes.
        while let Some((old, new, path)) = self.open.pop() {
            for pair in old.pairs::<Value, Value>() {
                let (key, value) = pair?;
                let name = key_name(&key);
                let place = || format!("{path}{name}");
                if !is_plain(&key) {
                    self.left_behind.add(&place(), "its key");
                } else if let Some(value) = self.value(value, place)?
                    && let Some(key) = self.value(key, String::new)?
                {
                    new.raw_set(key, value)?;
                }
            }
        }
        self.frozen
            .iter()
            .for_each(|table| table.set_readonly(true));
        Ok(())
    }
}

fn is_plain(key: &Value) -> bool {
    matches!(
        key,
        Value::Boolean(_)
            | Value::Integer(_)
            | Value::Number(_)
            | Value::Vector(_)
            | Value::LightUserData(_)
            | Value::String(_)
    )
}

/// `.name` or `[5]`, for a message.
fn key_name(key: &Value) -> String {
    match key {
        Value::String(text) => {
            let text = text.to_string_lossy();
            let cut: String = text.chars().take(MAX_KEY).collect();
            format!(".{}", one_line(&cut))
        }
        Value::Integer(number) => format!("[{number}]"),
        Value::Number(number) => format!("[{number}]"),
        other => format!("[{}]", other.type_name()),
    }
}
