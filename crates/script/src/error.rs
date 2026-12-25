//! Why a script stopped, with the file and the line, in one line of text.

use std::fmt::{self, Write};

use mlua::Lua;

/// What `error.rs` and the machine call the engine's own Lua code, which no trace shows.
pub(crate) const ENGINE_CHUNK: &str = "=engine";

/// A trace names this many places and looks at so many calls to find them.
const TRACE: usize = 4;
const TRACE_DEPTH: usize = 40;

/// A longer text of an error is cut.
const MAX_TEXT: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The file is no Luau; nothing of it ran.
    Syntax,
    /// The script did something that cannot be done, or called `error`.
    Run,
    /// It ran for too long.
    Time,
    /// All scripts together used too much memory.
    Memory,
}

/// A place in a script that was being run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSite {
    pub file: String,
    pub line: u32,
    /// The function there, if it has a name.
    pub function: Option<String>,
}

impl fmt::Display for CallSite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.file, self.line)?;
        match &self.function {
            Some(name) => write!(f, " in '{name}'"),
            None => Ok(()),
        }
    }
}

/// Why a script stopped. As text it is one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptError {
    pub kind: ErrorKind,
    pub file: String,
    /// Not known only when there was not even memory left to find it.
    pub line: Option<u32>,
    pub text: String,
    /// The calls that led there, the innermost first; of deep ones only the first few.
    pub trace: Vec<CallSite>,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.file)?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        write!(f, ": {}", self.text)?;
        // The first call is the place itself, unless `error` was told to blame another.
        let at_place = |site: &CallSite| site.file == self.file && Some(site.line) == self.line;
        let known = self.trace.first().is_some_and(at_place);
        let inner = self.trace.first().filter(|_| known);
        let name = inner.and_then(|site| site.function.as_deref());
        let calls = &self.trace[usize::from(known)..];
        if name.is_none() && calls.is_empty() {
            return Ok(());
        }
        f.write_str(" (")?;
        if let Some(name) = name {
            write!(f, "in '{name}'")?;
        }
        for (index, call) in calls.iter().enumerate() {
            let comma = if index > 0 || name.is_some() {
                ", "
            } else {
                ""
            };
            write!(f, "{comma}called from {call}")?;
        }
        f.write_char(')')
    }
}

impl std::error::Error for ScriptError {}

impl ScriptError {
    pub(crate) fn new(kind: ErrorKind, file: &str, text: impl Into<String>) -> Self {
        Self {
            kind,
            file: file.to_string(),
            line: None,
            text: text.into(),
            trace: Vec::new(),
        }
    }

    /// The error of the compiler for `file`. Its text begins with `line: `.
    pub(crate) fn syntax(file: &str, error: &mlua::Error) -> Self {
        let text = text_of(error);
        let numbered = text.split_once(": ").and_then(|(line, text)| {
            let line = line.trim_start_matches(':').parse().ok()?;
            Some((line, text.to_string()))
        });
        let (line, text) = match numbered {
            Some((line, text)) => (Some(line), text),
            None => (None, text),
        };
        Self {
            line,
            ..Self::new(ErrorKind::Syntax, file, one_line(&text))
        }
    }

    /// An error with `text` where the scripts are now. A text that Lua has begun with a place
    /// in one of `files`, or that a script has with `error(text, 2)`, keeps that place.
    pub(crate) fn here(lua: &Lua, kind: ErrorKind, text: &str, files: &[String]) -> Self {
        let trace = trace(lua);
        // A coroutine puts its own place before that of the error, so the last one counts.
        let (mut said, mut text) = (None, text);
        while let Some((file, line, rest)) = place_of(text, files) {
            (said, text) = (Some((file, line)), rest);
        }
        let (file, line) = match (said, trace.first()) {
            (Some((file, line)), _) => (file.to_string(), Some(line)),
            (None, Some(site)) => (site.file.clone(), Some(site.line)),
            (None, None) => (String::new(), None),
        };
        Self {
            kind,
            file,
            line,
            text: one_line(text),
            trace,
        }
    }
}

/// The place in one of `files` that a text begins with, and the rest of it.
fn place_of<'a, 'b>(text: &'a str, files: &'b [String]) -> Option<(&'b str, u32, &'a str)> {
    files.iter().find_map(|file| {
        let rest = text.strip_prefix(file.as_str())?.strip_prefix(':')?;
        let (line, rest) = rest.split_once(": ")?;
        Some((file.as_str(), line.parse().ok()?, rest))
    })
}

/// The calls of scripts that are running, the innermost first.
fn trace(lua: &Lua) -> Vec<CallSite> {
    let mut sites = Vec::new();
    for level in 0..TRACE_DEPTH {
        let site = lua.inspect_stack(level, |debug| {
            let source = debug.source();
            let file = source.short_src?;
            if source.what == "C" || source.source.as_deref() == Some(ENGINE_CHUNK) {
                return None;
            }
            Some(CallSite {
                file: file.into_owned(),
                line: u32::try_from(debug.current_line()?).ok()?,
                function: debug.names().name.map(|name| name.into_owned()),
            })
        });
        match site {
            None => break,
            Some(site) => sites.extend(site),
        }
        if sites.len() == TRACE {
            break;
        }
    }
    sites
}

/// `text` without line breaks and other control characters, and cut if it is very long.
pub(crate) fn one_line(text: &str) -> String {
    let mut line: String = text
        .chars()
        .take(MAX_TEXT)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if text.chars().nth(MAX_TEXT).is_some() {
        line.push_str("...");
    }
    line
}

/// What an error of `mlua` says, without its traces and its names of Rust types.
pub(crate) fn text_of(error: &mlua::Error) -> String {
    match error {
        mlua::Error::CallbackError { cause, .. } | mlua::Error::WithContext { cause, .. } => {
            text_of(cause)
        }
        mlua::Error::RuntimeError(text) | mlua::Error::MemoryError(text) => text.clone(),
        mlua::Error::SyntaxError { message, .. } => message.clone(),
        mlua::Error::BadArgument { pos, cause, .. } => match &**cause {
            mlua::Error::FromLuaConversionError { from, to, .. } => {
                let wanted = match to.as_str() {
                    "f64" => "number",
                    "Vector" => "vector",
                    other => other,
                };
                format!("argument {pos} must be a {wanted}, not {from}")
            }
            cause => format!("argument {pos}: {}", text_of(cause)),
        },
        other => other.to_string(),
    }
}
