//! A game whose rules are one script, with the functions of `trial.rs`.

use engine::{Error, Game, Setup, Tick};
use script::{Limits, Machine, Script, ScriptError, Value};

use super::trial::{LIBRARY, call};

/// An error stops the script and not the game.
pub struct Trial {
    machine: Machine,
    script: Option<Script>,
    /// Why the script stopped.
    pub error: Option<ScriptError>,
}

impl Trial {
    pub fn new(file: &str, text: &[u8], print: impl Fn(&str) + 'static) -> Result<Self, Error> {
        let mut machine = Machine::new(Limits::default(), &[LIBRARY], print)?;
        let (script, error) = match machine.load(file, text) {
            Ok(script) => (Some(script), None),
            Err(error) => (None, Some(error)),
        };
        Ok(Self {
            machine,
            script,
            error,
        })
    }

    fn handler(&mut self, cx: &mut Tick, name: &str, args: &[Value]) {
        let Some(script) = &self.script else { return };
        let mut host = |row: usize, args: &[Value]| call(cx, row, args);
        let result = self
            .machine
            .lend(&mut host, |lent| lent.call(script, name, args));
        if let Err(error) = result.and_then(|called| called) {
            self.error = Some(error);
            self.script = None;
        }
    }
}

impl Game for Trial {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        cx.level("gate")
    }

    fn start(&mut self, cx: &mut Tick) {
        self.handler(cx, "start", &[]);
    }

    fn tick(&mut self, cx: &mut Tick) {
        self.handler(cx, "tick", &[]);
    }
}
