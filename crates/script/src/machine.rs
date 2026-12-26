//! The machine that runs scripts.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;
use std::time::{Duration, Instant};

use engine::Error;
use engine::calls::CallValue;
use mlua::chunk::{ChunkMode, Compiler};
use mlua::state::{GcIncParams, GcMode};
use mlua::{Function as LuaFunction, LightUserData, Lua, LuaOptions, MultiValue, Table};

use crate::error::{ENGINE_CHUNK, ErrorKind, ScriptError, text_of};
use crate::limits::{Limits, TimeUp, Watchdog};
use crate::memory::{self, LeftBehind};
use crate::sandbox;
use crate::value::{from_lua, id_text, push_results, to_lua};

/// A longer file is no script.
pub(crate) const MAX_FILE_BYTES: usize = 1 << 20;

/// See `compile`.
const COMPILER_STACK: usize = 32 << 20;

/// Luau cuts longer names in its messages.
const MAX_NAME_BYTES: usize = 200;

/// Functions of Rust that scripts find in the table `name`.
#[derive(Clone, Copy, Debug)]
pub struct Library<'a> {
    pub name: &'a str,
    pub functions: &'a [Function<'a>],
}

/// One of a `Library`.
#[derive(Clone, Copy, Debug)]
pub struct Function<'a> {
    pub name: &'a str,
    /// It can wait for the disk, so its time is not the script's.
    pub waits: bool,
    /// Its second argument is a function of the script, which is not passed on. It runs after
    /// the call, and then comes a second call with the next number, which so belongs to this
    /// function too.
    pub encloses: bool,
}

impl<'a> Function<'a> {
    pub const fn new(name: &'a str) -> Self {
        Self {
            name,
            waits: false,
            encloses: false,
        }
    }
}

/// What a machine lends its scripts for a while: it is called with the number of a function,
/// counted through all libraries in their order, and what the script passes to it.
pub type Host<'a> = dyn FnMut(usize, &[CallValue]) -> Result<CallValue, Error> + 'a;

/// Where a file finds the others that it requires: the text of the one with this name, such as
/// `parts/score.luau`, or why there is none.
pub type Find<'a> = dyn FnMut(&str) -> Result<Vec<u8>, String> + 'a;

/// What the machine knows of a number of `Host`.
#[derive(Debug)]
struct Row {
    /// For example `game.remove`.
    name: String,
    waits: bool,
}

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

    /// The functions in the table that the file returned, with the lines where they begin,
    /// in the order of these.
    pub(crate) fn functions(&self) -> Vec<(u32, String)> {
        let mut found: Vec<_> = self
            .handlers
            .pairs::<mlua::Value, mlua::Value>()
            .filter_map(|pair| {
                let (mlua::Value::String(name), mlua::Value::Function(function)) = pair.ok()?
                else {
                    return None;
                };
                let line = u32::try_from(function.info().line_defined?).ok()?;
                Some((line, name.to_string_lossy()))
            })
            .collect();
        found.sort();
        found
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
    xpcall: LuaFunction,
    on_error: LuaFunction,
    rows: Vec<Row>,
    /// Bytes in use after the last time that all garbage was cleared away.
    held: Cell<usize>,
    /// Holds at 1 the function that scripts reach `Host` with, while it is lent, and at 2 the
    /// one that they reach `Find` with.
    lent: Table,
    /// See `busy`.
    busy: Cell<Duration>,
}

impl Machine {
    /// A machine whose scripts find `libraries`; `print` gets the lines that they print.
    pub fn new(
        limits: Limits,
        libraries: &[Library<'_>],
        print: impl Fn(&str) + 'static,
    ) -> Result<Self, Error> {
        Self::build(limits, libraries, print).map_err(|why| {
            let why = text_of(&why);
            Error::new(format!("the machine for scripts cannot start: {why}"))
        })
    }

    fn build(
        limits: Limits,
        libraries: &[Library<'_>],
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
        for name in ["print", "require"] {
            globals.raw_set(name, own.raw_get::<LuaFunction>(name)?)?;
        }
        let [reach, enclose, missing] =
            ["reach", "enclose", "missing"].map(|name| own.raw_get::<LuaFunction>(name));
        let (reach, enclose, missing) = (reach?, enclose?, missing?);
        let mut rows = Vec::new();
        for library in libraries {
            let table = lua.create_table()?;
            for function in library.functions {
                let name = format!("{}.{}", library.name, function.name);
                let make = if function.encloses { &enclose } else { &reach };
                let made: LuaFunction = make.call((rows.len(), name.as_str()))?;
                table.raw_set(function.name, made)?;
                if function.encloses {
                    rows.push(Row {
                        name: name.clone(),
                        waits: function.waits,
                    });
                }
                rows.push(Row {
                    name,
                    waits: function.waits,
                });
            }
            let meta = lua.create_table()?;
            meta.raw_set("__index", missing.call::<LuaFunction>(library.name)?)?;
            meta.set_readonly(true);
            table.set_metatable(Some(meta))?;
            globals.raw_set(library.name, table)?;
        }
        let ids = lua.create_table()?;
        let text = lua.create_function(|_, id: LightUserData| Ok(id_text(id)))?;
        ids.raw_set("__tostring", text)?;
        ids.raw_set("__metatable", "an id of the engine")?;
        ids.set_readonly(true);
        lua.set_type_metatable::<LightUserData>(Some(ids));

        reserve(&lua)?;
        collect_early(&lua);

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
            rows,
            held: Cell::new(0),
            lent,
            busy: Cell::new(Duration::ZERO),
        })
    }

    /// Runs a file, which has to return the table of its handlers. `file` is its name in
    /// errors. It can require no other.
    pub fn load(&mut self, file: &str, text: &[u8]) -> Result<Script, ScriptError> {
        self.load_with(file, text, &mut |_| {
            Err("there are no other files".to_string())
        })
    }

    /// `load` for a file that can require others. `require("parts/score")` asks `find` for
    /// `parts/score.luau`, once in the life of the machine, and gives what that file returns.
    pub fn load_with(
        &mut self,
        file: &str,
        text: &[u8],
        find: &mut Find<'_>,
    ) -> Result<Script, ScriptError> {
        let chunk = self.chunk(file, text)?;
        let failed = |error: mlua::Error| ScriptError::new(ErrorKind::Run, file, text_of(&error));
        let result = self.lua.scope(|scope| {
            let find = scope.create_function_mut(|lua, name: mlua::LuaString| {
                // What the machine itself needs is not held to the limit.
                let limit = lua.set_memory_limit(0)?;
                let found = match self.required(file, &name.to_string_lossy(), find) {
                    Ok(chunk) => (true, mlua::Value::Function(chunk)),
                    Err(why) => (false, mlua::Value::String(lua.create_string(why)?)),
                };
                lua.set_memory_limit(limit)?;
                Ok(found)
            })?;
            self.lent.raw_set(2, find)?;
            self.start_clock(self.limits.load);
            let returned = self.protected(file, &chunk, MultiValue::new());
            self.clock.stop();
            self.lent.raw_set(2, mlua::Nil)?;
            Ok(returned)
        });
        match result.map_err(failed)?? {
            mlua::Value::Table(handlers) => {
                if handlers.is_readonly() {
                    let text = "the table of handlers must not be frozen: the engine puts \
                                `state` into it";
                    return Err(ScriptError::new(ErrorKind::Run, file, text));
                }
                // The memory of the script, unless the file has made its own.
                self.give_state(&handlers).map_err(failed)?;
                Ok(Script {
                    file: file.to_string(),
                    handlers,
                })
            }
            other => {
                let other = other.type_name();
                let text = format!("the file has to return its table of handlers, not {other}");
                Err(ScriptError::new(ErrorKind::Run, file, text))
            }
        }
    }

    /// The code of the file that is required as `name`, while `main` is loaded.
    fn required(&self, main: &str, name: &str, find: &mut Find<'_>) -> Result<LuaFunction, String> {
        let file = format!("{name}.luau");
        if file == main {
            return Err(format!("{main} is the script that is loaded"));
        }
        if file.len() > MAX_NAME_BYTES {
            return Err("this name is too long for a script".to_string());
        }
        let text = self.clock.excuse(|| find(&file))?;
        self.chunk(&file, &text).map_err(|error| error.to_string())
    }

    /// The code of a file, with variables of its own.
    fn chunk(&self, file: &str, text: &[u8]) -> Result<LuaFunction, ScriptError> {
        let refuse = |text: &str| Err(ScriptError::new(ErrorKind::Syntax, file, text));
        if file.is_empty() || file.len() > MAX_NAME_BYTES || file.contains(char::is_control) {
            return refuse("this name cannot be one of a script");
        }
        if text.len() > MAX_FILE_BYTES {
            return refuse("the file is larger than 1 MB");
        }
        // Known from here on, so that an error of the compiler has its place too.
        let mut files = self.shared.files.borrow_mut();
        if !files.iter().any(|known| known == file) {
            files.push(file.to_string());
        }
        drop(files);
        // Whatever is in the file is read as text: bytecode, which Luau does not check, only
        // comes from this compiler.
        let bytecode = compile(&self.compiler, file, text)?;
        self.environment()
            .and_then(|variables| {
                self.lua
                    .load(bytecode)
                    .set_name(format!("@{file}"))
                    .set_mode(ChunkMode::Binary)
                    .set_environment(variables)
                    .into_function()
            })
            .map_err(|error| ScriptError::new(ErrorKind::Run, file, text_of(&error)))
    }

    /// Gives `to`, a script of this machine, what `from` of another machine has in its
    /// `state`; what of it cannot be copied. After an error `to` is not to be used.
    pub(crate) fn carry(&self, from: &Script, to: &Script) -> Result<LeftBehind, String> {
        let left_behind = memory::carry(&self.lua, &from.handlers, &to.handlers)
            .map_err(|error| text_of(&error))?;
        // The other machine has kept to its limit, so this one cannot be far above it.
        self.clear_garbage();
        if self.lua.used_memory() > self.limits.memory {
            return Err(memory_text(self.limits));
        }
        Ok(left_behind)
    }

    /// How long the scripts have run while the machine was last lent, without their waiting
    /// for the disk.
    pub(crate) fn busy(&self) -> Duration {
        self.busy.get()
    }

    fn give_state(&self, handlers: &Table) -> mlua::Result<()> {
        if handlers.raw_get::<mlua::Value>("state")?.is_nil() {
            handlers.raw_set("state", self.lua.create_table()?)?;
        }
        Ok(())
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
        self.clock.start(limit, self.limits.wait);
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
                // Whether it worked, then the results or the text of the error.
                let failed = |why: &str| {
                    let why = mlua::Value::String(lua.create_string(why)?);
                    Ok(MultiValue::from_iter([mlua::Value::Boolean(false), why]))
                };
                let (Some(called), false) = (self.rows.get(row), broken.get()) else {
                    return failed(BROKEN);
                };
                let args = match arguments(&args) {
                    Ok(args) => args,
                    Err(why) => return failed(&format!("{}: {why}", called.name)),
                };
                let mut run = || catch_unwind(AssertUnwindSafe(|| host(row, &args)));
                let result = if called.waits {
                    self.clock.excuse(run)
                } else {
                    run()
                };
                match result {
                    Ok(Ok(value)) => {
                        // Each write to a table is guarded while there is a limit, which costs
                        // more than all the rest. What the engine gives is small and counts
                        // from the next thing on that the script needs memory for.
                        let limit = lua.set_memory_limit(0)?;
                        let mut results = MultiValue::with_capacity(2);
                        results.push_back(mlua::Value::Boolean(true));
                        let pushed = push_results(&value, lua, &mut results);
                        lua.set_memory_limit(limit)?;
                        pushed.map(|()| results)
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
            let began = Instant::now();
            self.start_clock(self.limits.step);
            let result = run(&Lent {
                machine: self,
                broken: &broken,
            });
            self.clock.stop();
            let busy = began.elapsed().saturating_sub(self.clock.waited());
            self.busy.set(busy);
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
        function: &LuaFunction,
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
    pub fn call(
        &self,
        script: &Script,
        name: &str,
        args: &[CallValue],
    ) -> Result<bool, ScriptError> {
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
            all.push_back(to_lua(arg, &machine.lua).map_err(failed)?);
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

fn arguments(args: &MultiValue) -> Result<Vec<CallValue>, String> {
    let convert = |(index, value): (usize, &mlua::Value)| {
        from_lua(value).map_err(|what| {
            // `game:remove(it)` passes `game` itself first.
            let colon = if index == 0 && value.is_table() {
                "; if there is a colon before the name of the call, write a dot"
            } else {
                ""
            };
            format!("argument {}: {what} cannot be passed{colon}", index + 1)
        })
    };
    args.iter().enumerate().map(convert).collect()
}

/// Luau picks the moment to clear garbage away by the clock, so on a busy computer it begins
/// late. With its own goal, twice what is in use, a script that holds half of what is allowed
/// then runs into the limit now and then. With this goal there is room to be late in.
fn collect_early(lua: &Lua) {
    let params = GcIncParams::default().goal(130).step_multiplier(300);
    lua.gc_set_mode(GcMode::Incremental(params));
}

/// `mlua` takes a piece of memory for each function of Rust that is running and keeps it for
/// the next one. Without one at hand, `on_error` could not even begin when the memory is used
/// up, and the error would have no line. So a few functions run inside each other here.
fn reserve(lua: &Lua) -> mlua::Result<()> {
    let nested = lua.create_function(|_, (own, more): (LuaFunction, u32)| match more {
        0 => Ok(()),
        _ => own.call((own.clone(), more - 1)),
    })?;
    nested.call((nested.clone(), 4))
}

/// The function that Luau calls with an error while the calls that led to it still stand.
fn on_error(lua: &Lua, shared: &Rc<Shared>, limits: Limits) -> mlua::Result<LuaFunction> {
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
