//! The machine that runs scripts.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use std::time::Duration;

use engine::Error;
use mlua::chunk::{ChunkMode, Compiler};
use mlua::{Function, Lua, LuaOptions, MultiValue, Table};

use crate::error::{ENGINE_CHUNK, ErrorKind, ScriptError, text_of};
use crate::limits::{Limits, TimeUp, Watchdog};
use crate::sandbox;
use crate::value::Value;

/// A longer file is no script.
const MAX_FILE_BYTES: usize = 1 << 20;

/// See `compile`.
const COMPILER_STACK: usize = 32 << 20;

/// Luau cuts longer names in its messages.
const MAX_NAME_BYTES: usize = 200;

/// Functions of Rust that scripts find in the table `name`.
#[derive(Clone, Copy, Debug)]
pub struct Library {
    pub name: &'static str,
    pub functions: &'static [&'static str],
}

/// What a machine lends its scripts for a while: it is called with the number of a function,
/// counted through all libraries in their order, and what the script passes to it.
pub type Host<'a> = dyn FnMut(usize, &[Value]) -> Result<Value, Error> + 'a;

/// A script that has been loaded: the table of handlers that its file returned.
#[derive(Debug)]
pub struct Script {
    file: String,
    handlers: Table,
}

impl Script {
    /// The name that it was loaded with.
    pub fn file(&self) -> &str {
        &self.file
    }
}

/// What the callbacks of the machine share with it.
#[derive(Debug, Default)]
struct Shared {
    /// The files that were loaded, to know a place in an error's text.
    files: RefCell<Vec<String>>,
    /// The error of the script that runs, found while its calls still stood.
    error: RefCell<Option<ScriptError>>,
    /// The time that the running scripts have.
    limit: Cell<Duration>,
}

/// Runs scripts, which can reach nothing but the functions lent to them.
#[derive(Debug)]
pub struct Machine {
    // Dropped before Lua, which its thread interrupts.
    clock: Watchdog,
    lua: Lua,
    limits: Limits,
    shared: Rc<Shared>,
    compiler: Compiler,
    /// The variables that all scripts can read and none can write.
    globals: Table,
    xpcall: Function,
    on_error: Function,
    /// Bytes in use after the last time that all garbage was cleared away.
    held: Cell<usize>,
    /// Holds at 1 the function that scripts reach `Host` with, while it is lent.
    lent: Table,
}

impl Machine {
    /// A machine whose scripts find `libraries`; `print` gets the lines that they print.
    pub fn new(
        limits: Limits,
        libraries: &[Library],
        print: impl Fn(&str) + 'static,
    ) -> Result<Self, Error> {
        Self::build(limits, libraries, print).map_err(|why| {
            let why = text_of(&why);
            Error::new(format!("the machine for scripts cannot start: {why}"))
        })
    }

    fn build(
        limits: Limits,
        libraries: &[Library],
        print: impl Fn(&str) + 'static,
    ) -> mlua::Result<Self> {
        let lua = Lua::new_with(sandbox::libraries(), LuaOptions::new())?;
        let globals = lua.globals();
        sandbox::clean(&lua, &globals)?;
        let compiler = sandbox::compiler();

        let lent = lua.create_table()?;
        let write = lua.create_function(move |_, line: mlua::LuaString| {
            print(&line.to_string_lossy());
            Ok(())
        })?;
        let own: Table = lua
            .load(include_str!("engine.luau"))
            .set_name(ENGINE_CHUNK)
            .call((&lent, write))?;
        globals.raw_set("print", own.raw_get::<Function>("print")?)?;
        let reach: Function = own.raw_get("reach")?;
        let mut row = 0;
        for library in libraries {
            let table = lua.create_table()?;
            for name in library.functions {
                let full = format!("{}.{name}", library.name);
                table.raw_set(*name, reach.call::<Function>((row, full))?)?;
                row += 1;
            }
            globals.raw_set(library.name, table)?;
        }

        let shared = Rc::new(Shared::default());
        let time_up = TimeUp::default();
        let on_error = on_error(&lua, &shared, limits)?;
        let interrupt = interrupt(&lua, &shared, &time_up);
        let clock = Watchdog::new(time_up, interrupt)
            .map_err(|why| mlua::Error::runtime(format!("no thread: {why}")))?;
        let xpcall = globals.raw_get("xpcall")?;
        // Every library is read-only from here on.
        lua.sandbox(true)?;
        Ok(Self {
            clock,
            lua,
            limits,
            shared,
            compiler,
            globals,
            xpcall,
            on_error,
            held: Cell::new(0),
            lent,
        })
    }

    /// Runs a file, which has to return the table of its handlers. `file` is its name in
    /// errors.
    pub fn load(&mut self, file: &str, text: &[u8]) -> Result<Script, ScriptError> {
        let refuse = |text: &str| Err(ScriptError::new(ErrorKind::Syntax, file, text));
        if file.is_empty() || file.len() > MAX_NAME_BYTES || file.contains(char::is_control) {
            return refuse("this name cannot be one of a script");
        }
        if text.len() > MAX_FILE_BYTES {
            return refuse("the file is larger than 1 MB");
        }
        // Whatever is in the file is read as text: bytecode, which Luau does not check, only
        // comes from this compiler.
        let bytecode = compile(&self.compiler, file, text)?;
        let chunk = self
            .environment()
            .and_then(|variables| {
                self.lua
                    .load(bytecode)
                    .set_name(format!("@{file}"))
                    .set_mode(ChunkMode::Binary)
                    .set_environment(variables)
                    .into_function()
            })
            .map_err(|error| ScriptError::new(ErrorKind::Run, file, text_of(&error)))?;
        let mut files = self.shared.files.borrow_mut();
        if !files.iter().any(|known| known == file) {
            files.push(file.to_string());
        }
        drop(files);
        self.start_clock(self.limits.load);
        let returned = self.protected(file, &chunk, MultiValue::new());
        self.clock.stop();
        match returned? {
            mlua::Value::Table(handlers) => Ok(Script {
                file: file.to_string(),
                handlers,
            }),
            other => {
                let other = other.type_name();
                let text = format!("the file has to return its table of handlers, not {other}");
                Err(ScriptError::new(ErrorKind::Run, file, text))
            }
        }
    }

    /// Luau clears garbage away in small parts, and not at once when it runs into the limit.
    /// So that no script pays for what another has left, all of it goes when three quarters of
    /// what could be free are taken. No code of a script runs in this.
    fn clear_garbage(&self) {
        let limit = self.limits.memory;
        let free = limit.saturating_sub(self.held.get());
        if self.lua.used_memory() > limit - free / 4 {
            // It fails only for a Lua that calls scripts for it, which Luau does not.
            let _ = self.lua.gc_collect();
            self.held.set(self.lua.used_memory());
        }
    }

    fn start_clock(&self, limit: Duration) {
        self.shared.limit.set(limit);
        self.clock.start(limit);
    }

    /// Variables of a script's own, over those that all scripts read.
    fn environment(&self) -> mlua::Result<Table> {
        let (variables, meta) = (self.lua.create_table()?, self.lua.create_table()?);
        meta.raw_set("__index", &self.globals)?;
        meta.set_readonly(true);
        variables.set_metatable(Some(meta))?;
        // As the sandbox does it for the variables of the machine: Luau may take the libraries
        // for what they are.
        variables.set_safeenv(true);
        Ok(variables)
    }

    /// Lends `host` to the scripts that `run` calls, which have to be done within the time
    /// of a step together. When it returns, a function that a script has kept refuses to work.
    ///
    /// A panic of `host` goes on after the script has been left: no script can catch it.
    pub fn lend<R>(
        &mut self,
        host: &mut Host<'_>,
        run: impl FnOnce(&Lent<'_>) -> R,
    ) -> Result<R, ScriptError> {
        let panic: Cell<Option<Box<dyn Any + Send>>> = Cell::new(None);
        let broken = Cell::new(false);
        let result = self.lua.scope(|scope| {
            let call = scope.create_function_mut(|lua, (row, args): (usize, MultiValue)| {
                // Whether it worked, then the value or the text of the error.
                let failed = |why: &str| Ok((false, mlua::Value::String(lua.create_string(why)?)));
                if broken.get() {
                    return failed(BROKEN);
                }
                let args = match arguments(&args) {
                    Ok(args) => args,
                    Err(why) => return failed(&why),
                };
                match catch_unwind(AssertUnwindSafe(|| host(row, &args))) {
                    Ok(Ok(value)) => {
                        // Each write to a table is guarded while there is a limit, which costs
                        // more than all the rest. What the engine gives is small and counts
                        // from the next thing on that the script needs memory for.
                        let limit = lua.set_memory_limit(0)?;
                        let value = value.to_lua(lua);
                        lua.set_memory_limit(limit)?;
                        Ok((true, value?))
                    }
                    Ok(Err(error)) => failed(&error.to_string()),
                    Err(payload) => {
                        broken.set(true);
                        panic.set(Some(payload));
                        failed(BROKEN)
                    }
                }
            })?;
            self.lent.raw_set(1, call)?;
            self.start_clock(self.limits.step);
            let result = run(&Lent {
                machine: self,
                broken: &broken,
            });
            self.clock.stop();
            self.lent.raw_set(1, mlua::Nil)?;
            Ok(result)
        });
        if let Some(payload) = panic.take() {
            resume_unwind(payload);
        }
        result.map_err(|error| ScriptError::new(ErrorKind::Run, "", text_of(&error)))
    }

    /// Calls a function of a script within the limits. The clock runs already.
    fn protected(
        &self,
        file: &str,
        function: &Function,
        args: MultiValue,
    ) -> Result<mlua::Value, ScriptError> {
        let shared = &self.shared;
        *shared.error.borrow_mut() = None;
        // What the machine itself needs, before and after, is not held to the limit.
        let limited = self.lua.set_memory_limit(self.limits.memory);
        let mut all = MultiValue::with_capacity(args.len() + 2);
        all.push_back(mlua::Value::Function(function.clone()));
        all.push_back(mlua::Value::Function(self.on_error.clone()));
        all.extend(args);
        let result = limited.and_then(|_| self.xpcall.call::<(bool, mlua::Value)>(all));
        // It fails only for a Lua that somebody else has made.
        let _ = self.lua.set_memory_limit(0);
        self.clear_garbage();

        let error = match (shared.error.borrow_mut().take(), result) {
            // A script that caught the end of its time is stopped all the same.
            (Some(error), _) if error.kind == ErrorKind::Time => error,
            (_, Ok((true, value))) => return Ok(value),
            (Some(error), _) => error,
            // The error came while the machine looked at another.
            (None, Ok((false, value))) => {
                let text = value.as_string().map(|text| text.to_string_lossy());
                unplaced(file, text.unwrap_or_default(), self.limits)
            }
            (None, Err(error)) => unplaced(file, text_of(&error), self.limits),
        };
        if error.kind == ErrorKind::Time {
            // The next script of the step has its own time.
            self.start_clock(self.limits.step);
        }
        Err(error)
    }
}

/// A machine with something lent to it.
pub struct Lent<'a> {
    machine: &'a Machine,
    broken: &'a Cell<bool>,
}

impl Lent<'_> {
    /// Calls the handler `name` of a script, as `script:name(...)`. What it returns is not
    /// looked at. Returns whether the script has the handler.
    pub fn call(&self, script: &Script, name: &str, args: &[Value]) -> Result<bool, ScriptError> {
        let machine = self.machine;
        let file = script.file();
        let failed = |error: mlua::Error| ScriptError::new(ErrorKind::Run, file, text_of(&error));
        if self.broken.get() {
            return Err(ScriptError::new(ErrorKind::Run, file, BROKEN));
        }
        let function = match script.handlers.raw_get(name).map_err(failed)? {
            mlua::Value::Nil => return Ok(false),
            mlua::Value::Function(function) => function,
            other => {
                let text = format!("'{name}' is not a function but {}", other.type_name());
                return Err(ScriptError::new(ErrorKind::Run, file, text));
            }
        };
        let mut all = MultiValue::with_capacity(args.len() + 1);
        all.push_back(mlua::Value::Table(script.handlers.clone()));
        for arg in args {
            all.push_back(arg.to_lua(&machine.lua).map_err(failed)?);
        }
        machine.protected(file, &function, all).map(|_| true)
    }
}

/// Luau's compiler calls itself for what is nested and allows about 1000 levels, for which it
/// needs more than the 1 MB of stack that the main thread has on Windows. So it gets a thread
/// of its own; only what is used of the stack takes memory.
fn compile(compiler: &Compiler, file: &str, text: &[u8]) -> Result<Vec<u8>, ScriptError> {
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("script compiler".into())
            .stack_size(COMPILER_STACK)
            .spawn_scoped(scope, || {
                let compiled = compiler.compile(text);
                compiled.map_err(|error| ScriptError::syntax(file, &error))
            })
            .map_err(|why| {
                let text = format!("no thread to compile it: {why}");
                ScriptError::new(ErrorKind::Run, file, text)
            })?;
        thread.join().unwrap_or_else(|panic| resume_unwind(panic))
    })
}

/// An error whose place could not be found: it came while the machine looked at another one,
/// for which there was no memory left.
fn unplaced(file: &str, text: String, limits: Limits) -> ScriptError {
    if text == NO_MEMORY {
        return ScriptError::new(ErrorKind::Memory, file, memory_text(limits));
    }
    ScriptError::new(ErrorKind::Run, file, text)
}

/// What a script and its caller hear after a panic of the host, which goes on afterwards.
const BROKEN: &str = "the engine has failed";

/// What Luau says when an allocation fails.
const NO_MEMORY: &str = "not enough memory";

fn memory_text(limits: Limits) -> String {
    let megabytes = limits.memory >> 20;
    format!("not enough memory: all scripts together may use {megabytes} MB")
}

fn arguments(args: &MultiValue) -> Result<Vec<Value>, String> {
    let convert = |(index, value)| {
        Value::from_lua(value)
            .map_err(|what| format!("argument {}: {what} cannot be passed", index + 1))
    };
    args.iter().enumerate().map(convert).collect()
}

/// The function that Luau calls with an error while the calls that led to it still stand.
fn on_error(lua: &Lua, shared: &Rc<Shared>, limits: Limits) -> mlua::Result<Function> {
    let shared = Rc::clone(shared);
    lua.create_function(move |lua, value: mlua::Value| {
        // To look at an error takes a little memory, which may be just what was missing.
        lua.set_memory_limit(0)?;
        let mut error = shared.error.borrow_mut();
        if error.is_some() {
            return Ok(());
        }
        let text = match &value {
            mlua::Value::String(text) => text.to_string_lossy(),
            mlua::Value::Integer(number) => number.to_string(),
            mlua::Value::Number(number) => number.to_string(),
            mlua::Value::Error(error) => text_of(error),
            other => format!(
                "the script called error() with a value of type {}",
                other.type_name()
            ),
        };
        let (kind, text) = match text.as_str() {
            NO_MEMORY => (ErrorKind::Memory, memory_text(limits)),
            _ => (ErrorKind::Run, text),
        };
        *error = Some(ScriptError::here(lua, kind, &text, &shared.files.borrow()));
        Ok(())
    })
}

/// Stops the scripts when their time is up, at the next loop or call. From then on each loop
/// and call fails until all scripts have been left, so a script cannot go on by catching it.
fn interrupt(lua: &Lua, shared: &Rc<Shared>, time_up: &TimeUp) -> mlua::InterruptHandle {
    let again: Rc<OnceCell<mlua::InterruptHandle>> = Rc::default();
    let handle = lua.set_interrupt_oneshot({
        let (again, shared, time_up) = (Rc::clone(&again), Rc::clone(shared), time_up.clone());
        move |lua| {
            if !time_up.is_over() {
                return Ok(mlua::VmState::Continue);
            }
            if let Some(handle) = again.get() {
                handle.arm();
            }
            let limit = shared.limit.get().as_secs_f32();
            let text = format!("stopped after {limit} s; is this a loop without an end?");
            let mut error = shared.error.borrow_mut();
            if error
                .as_ref()
                .is_none_or(|error| error.kind != ErrorKind::Time)
            {
                *error = Some(ScriptError::here(lua, ErrorKind::Time, &text, &[]));
            }
            Err(mlua::Error::runtime(text))
        }
    });
    // It was empty until here.
    let _ = again.set(handle.clone());
    handle
}
