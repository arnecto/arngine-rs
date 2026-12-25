//! What the tests of the machine share.
#![allow(dead_code, reason = "not every test uses all of it")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use engine::Error;
use script::{CallValue, Function, Library, Limits, Machine, ScriptError};

/// `test.echo` gives back what it gets.
pub const TEST: Library<'static> = Library {
    name: "test",
    functions: &[Function::new("echo"), Function::new("fail")],
};

/// Long enough for a busy computer, and for a test that uses the memory up.
pub const LIMITS: Limits = Limits {
    memory: 64 << 20,
    load: Duration::from_secs(20),
    step: Duration::from_secs(20),
    wait: Duration::from_secs(20),
};

pub const SHORT: Limits = Limits {
    load: Duration::from_millis(300),
    step: Duration::from_millis(200),
    ..LIMITS
};

pub struct Bench {
    pub machine: Machine,
    printed: Rc<RefCell<Vec<String>>>,
}

pub fn echo(row: usize, args: &[CallValue]) -> Result<CallValue, Error> {
    match row {
        0 => Ok(args.first().cloned().unwrap_or_default()),
        _ => Err("it does not work".into()),
    }
}

impl Bench {
    pub fn new() -> Self {
        Self::with(LIMITS)
    }

    /// For scripts that have to be stopped by the clock.
    pub fn impatient() -> Self {
        Self::with(SHORT)
    }

    pub fn with(limits: Limits) -> Self {
        let printed: Rc<RefCell<Vec<String>>> = Rc::default();
        let lines = Rc::clone(&printed);
        let print = move |line: &str| lines.borrow_mut().push(line.to_string());
        let machine = Machine::new(limits, &[TEST], print).expect("a machine");
        Self { machine, printed }
    }

    /// What was printed since the last time.
    pub fn printed(&self) -> Vec<String> {
        self.printed.take()
    }

    /// Loads a script and calls its handler `run`.
    pub fn run_file(&mut self, text: &str) -> Result<(), ScriptError> {
        let script = self.machine.load("test.luau", text.as_bytes())?;
        self.machine
            .lend(&mut echo, |lent| lent.call(&script, "run", &[]))?
            .map(|called| assert!(called, "no handler"))
    }

    /// Runs `body` in a handler. Its first line is line 1 of the file.
    pub fn run(&mut self, body: &str) -> Result<(), ScriptError> {
        self.run_file(&format!(
            "local Main = {{}} function Main:run() {body}\nend return Main"
        ))
    }

    /// The text of the value of an expression.
    pub fn eval(&mut self, expression: &str) -> String {
        self.run(&format!("print({expression})"))
            .unwrap_or_else(|error| panic!("{expression}: {error}"));
        self.printed().join("\n")
    }
}
