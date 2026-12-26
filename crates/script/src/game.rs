//! A game whose rules are a script: `scripts/main.luau` of a project.
//!
//! Every error of the script stops the script and not the program: it is one line of the
//! console and a panel on the screen, and the simulation goes on. The script goes on when its
//! file is saved again, and begins again with the next start of the level.
//!
//! A saved file is taken over between two steps (`Game::files_changed`), also while the game is
//! paused: a new machine with the new code gets what the old one has in `self.state`. If the
//! new code does not even load, the old one goes on.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use engine::calls::{Call, CallValue, Run, Shown, Sort, calls};
use engine::module::log;
use engine::{Error, Event, Game, Place, Setup, Tick, Ui};

use crate::error::one_line;
use crate::files::Files;
use crate::handlers::{meant, told};
use crate::limits::Limits;
use crate::machine::{Function, Library, Machine, Script};

/// Where the lines of the console come from.
const SOURCE: &str = "script";

// What a script can leave with the engine is outside of its memory, so it has limits of its
// own. No honest script comes near them.
const MAX_TIMERS: usize = 1000;
const MAX_TIMER_NAME: usize = 64;
const MAX_SHOWN: usize = 500;
const MAX_SHOWN_TEXT: usize = 1000;

/// Letters in a line of the panel that shows an error.
const PANEL_WIDTH: usize = 70;

/// A script that takes more of each step is told about: a step has 16.7 ms for everything.
const SLOW: Duration = Duration::from_millis(4);
/// Over so many steps, so that one that the computer has held up does not count.
const PACE_STEPS: u32 = 60;

/// How much of the steps the script takes.
#[derive(Default)]
struct Pace {
    steps: u32,
    busy: Duration,
    told: bool,
}

impl Pace {
    /// Counts a step; the mean time of the last ones, once, if it is too much.
    fn add(&mut self, busy: Duration) -> Option<Duration> {
        self.busy += busy;
        self.steps += 1;
        if self.steps < PACE_STEPS {
            return None;
        }
        let mean = std::mem::take(&mut self.busy) / PACE_STEPS;
        self.steps = 0;
        let tell = mean > SLOW && !self.told;
        self.told |= tell;
        tell.then_some(mean)
    }
}

/// Files that were saved and do not load.
struct Refused {
    files: Files,
    why: String,
}

/// What a number of `machine::Host` is.
#[derive(Clone, Copy)]
enum Row {
    Call(&'static Call),
    PanelEnd,
}

/// The names of the running timers, by their number.
type Timers = BTreeMap<u32, Option<String>>;

/// The panels of a script, as `ui` made them in the last step.
type Panels = Vec<(Place, Vec<Shown>)>;

/// The game of a script. `Program` runs it as it runs one in Rust.
pub struct ScriptGame {
    level: Option<String>,
    limits: Limits,
    /// Those that the script is from, or will be at the next start of the level.
    files: Files,
    /// Those that were saved after them, if they cannot take their place.
    refused: Option<Refused>,
    /// Why the first level is not there.
    level_error: Option<String>,
    rows: Vec<Row>,
    /// The script, once it was loaded. A stopped one is kept for what it remembers.
    loaded: Option<(Machine, Script)>,
    /// Why it does not run.
    stopped: Option<String>,
    /// Its `start` was done in this level. If not, a new file cannot go on where it is.
    begun: bool,
    /// The script had taken the mouse when it stopped; it gets it back when it goes on.
    had_mouse: bool,
    /// The next start of the level comes while the game is paused, and it stays so.
    stay_paused: bool,
    pace: Pace,
    /// Those of the step, until its `tick`; while the script is stopped only those of timers
    /// and clips, which it hears of when it goes on.
    events: Vec<Event>,
    timers: Timers,
    panels: Panels,
}

impl ScriptGame {
    /// The game of `main.luau` in `folder` and of what that requires there. A script that is
    /// not there or cannot be read is reported when the game starts, as an error in it is.
    ///
    /// With `Program::watch` for the same folder a saved script is taken over while the game
    /// runs.
    pub fn open(folder: &Path) -> Self {
        Self::of(Files::of_folder(folder))
    }

    /// What is wrong with `main.luau` in `folder`, or with what it requires, if it does not
    /// load. A mistake that shows only when a line runs is not found. For whoever wants to
    /// know without playing.
    pub fn check(folder: &Path) -> Result<(), String> {
        let mut game = Self::open(folder);
        let mut files = std::mem::take(&mut game.files);
        game.machine(&mut files).map(drop)
    }

    /// The game of a script that is not in a file; `name` is for its errors.
    pub fn with_text(name: &str, text: &str) -> Self {
        Self::of(Files::of_text(name, text))
    }

    fn of(files: Files) -> Self {
        Self {
            level: None,
            limits: Limits::default(),
            files,
            refused: None,
            level_error: None,
            rows: Vec::new(),
            loaded: None,
            stopped: None,
            begun: false,
            had_mouse: false,
            stay_paused: false,
            pace: Pace::default(),
            events: Vec::new(),
            timers: Timers::new(),
            panels: Panels::new(),
        }
    }

    /// The level that the game begins with; without this it is the empty ground.
    pub fn level(mut self, name: &str) -> Self {
        self.level = Some(name.to_string());
        self
    }

    /// Other limits of memory and time than the usual ones.
    pub fn limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Why the script does not run; `None` while it does.
    pub fn stopped(&self) -> Option<&str> {
        self.stopped.as_deref()
    }

    /// Why the script is not the one that was saved last; `None` while it is.
    pub fn refused(&self) -> Option<&str> {
        self.refused.as_ref().map(|refused| refused.why.as_str())
    }

    /// What the script shows, as it left it in the last step.
    pub fn panels(&self) -> &[(Place, Vec<Shown>)] {
        &self.panels
    }

    fn stop(&mut self, why: String) {
        log::error(SOURCE, &why);
        self.stopped = Some(why);
        self.panels.clear();
    }

    /// A machine that has loaded the script of `files`.
    fn machine(&mut self, files: &mut Files) -> Result<(Machine, Script), String> {
        let name = files.main().to_string();
        let text = files.text(&name)?;
        let mut names: [Vec<Function<'static>>; 2] = Default::default();
        let mut rows: [Vec<Row>; 2] = Default::default();
        let tables = ["game", "ui"];
        for call in calls() {
            let table = usize::from(call.table() == tables[1]);
            let encloses = matches!(call.run, Run::Panel(_));
            names[table].push(Function {
                waits: call.waits,
                encloses,
                ..Function::new(call.name)
            });
            rows[table].push(Row::Call(call));
            if encloses {
                rows[table].push(Row::PanelEnd);
            }
        }
        self.rows = rows.concat();
        let libraries: Vec<_> = tables
            .iter()
            .zip(&names)
            .map(|(name, functions)| Library { name, functions })
            .collect();
        let print = |line: &str| log::info(SOURCE, one_line(line));
        let mut machine =
            Machine::new(self.limits, &libraries, print).map_err(|why| why.to_string())?;
        let script = machine
            .load_with(&name, &text, &mut |file| files.text(file))
            .map_err(|error| error.to_string())?;
        if !std::mem::replace(&mut files.looked_at, true) {
            for (line, function) in script.functions() {
                if let Some(meant) = meant(&function) {
                    let line = format!(
                        "{name}:{line}: the engine never calls '{function}'; is it meant to be \
                         '{meant}'?"
                    );
                    log::warning(SOURCE, one_line(&line));
                }
            }
        }
        Ok((machine, script))
    }

    /// Calls the handlers of the events, then `moment`, then `ui`. They share the time of a
    /// step.
    fn run(&mut self, cx: &mut Tick, moment: &str) {
        let Some((machine, script)) = self.loaded.as_mut().filter(|_| self.stopped.is_none())
        else {
            self.keep_own_events();
            return;
        };
        self.panels.clear();
        let desk = Desk {
            rows: &self.rows,
            timers: RefCell::new(&mut self.timers),
            panels: RefCell::new(&mut self.panels),
            showing: Cell::new(false),
            open: Cell::new(false),
        };
        // A repaired script hears of its timers when the game goes on, not while it is paused.
        let count = if moment == "tick" {
            self.events.len()
        } else {
            0
        };
        let events = &self.events[..count];
        let told_of = Cell::new(0);
        let mut host = |row: usize, args: &[CallValue]| desk.call(cx, row, args);
        let result = machine.lend(&mut host, |lent| {
            for event in events {
                told_of.set(told_of.get() + 1);
                let Some((handler, mut args)) = told(event) else {
                    continue;
                };
                if let [name, CallValue::Id(Sort::Timer, number)] = &mut args[..] {
                    match desk.timers.borrow_mut().remove(number) {
                        Some(of) => *name = of.map_or(CallValue::Nothing, CallValue::Text),
                        // An earlier handler of this step has stopped it.
                        None => continue,
                    }
                }
                lent.call(script, handler, &args)?;
            }
            lent.call(script, moment, &[])?;
            desk.showing.set(true);
            lent.call(script, "ui", &[])
        });
        let slow = self.pace.add(machine.busy());
        // The one that failed is over, too.
        self.events.drain(..told_of.get());
        if let Err(error) = result.and_then(|called| called) {
            self.keep_own_events();
            self.stop(error.to_string());
            // Nobody listens to it now, and whoever repairs the script needs it.
            self.had_mouse = cx.mouse_captured();
            cx.capture_mouse(false);
        } else if let Some(mean) = slow {
            let (name, mean) = (self.files.main(), mean.as_secs_f32() * 1000.0);
            let limit = SLOW.as_millis();
            let line = format!(
                "{name}: the scripts take {mean:.1} ms of a step; with more than {limit} ms the \
                 game may stutter"
            );
            log::warning(SOURCE, line);
        }
    }

    /// A timer and a clip that plays once are the script's own and may be what keeps it going,
    /// so their end is not lost while the script is stopped. All else that happens then is.
    fn keep_own_events(&mut self) {
        let own =
            |event: &Event| matches!(event, Event::TimerDone(_) | Event::AnimationDone { .. });
        self.events.retain(own);
    }

    /// Saved files that do not load. There is one line for them, however often the script that
    /// goes on is asked.
    fn refuse(&mut self, files: Files, why: String) {
        if !self.begun {
            // There is no better one.
            self.files = files;
            self.refused = None;
            return self.stop(why);
        }
        match self.stopped {
            None => log::error(
                SOURCE,
                format_args!("{why}; the script from before goes on"),
            ),
            Some(_) => log::error(SOURCE, &why),
        }
        self.refused = Some(Refused { files, why });
    }

    /// Gives the script that was loaded what the one before remembers; whether it can go on in
    /// its place.
    fn hand_over(&mut self, machine: Machine, script: Script) -> bool {
        let Some((_, before)) = self.loaded.as_ref().filter(|_| self.begun) else {
            return false;
        };
        let name = script.file();
        match machine.carry(before, &script) {
            Ok(left_behind) => {
                if !left_behind.is_empty() {
                    let line = format!(
                        "{name}: the new script does not get {left_behind}; `self.state` keeps \
                         only numbers, texts, booleans, vectors, ids and tables of them"
                    );
                    log::warning(SOURCE, one_line(&line));
                }
            }
            Err(why) => {
                let line = format!("{name}: the new script cannot get `self.state`: {why}");
                log::warning(SOURCE, one_line(&line));
                return false;
            }
        }
        self.loaded = Some((machine, script));
        self.stopped = None;
        self.pace = Pace::default();
        true
    }
}

/// Answers the calls of a script in one step.
struct Desk<'a> {
    rows: &'a [Row],
    timers: RefCell<&'a mut Timers>,
    panels: RefCell<&'a mut Panels>,
    /// `ui` runs, which can ask and show but not command.
    showing: Cell<bool>,
    /// The last panel is the one that is being filled.
    open: Cell<bool>,
}

impl Desk<'_> {
    fn call(&self, cx: &mut Tick, row: usize, args: &[CallValue]) -> Result<CallValue, Error> {
        let call = match self.rows.get(row) {
            Some(Row::Call(call)) => *call,
            Some(Row::PanelEnd) => {
                self.open.set(false);
                return Ok(CallValue::Nothing);
            }
            None => return Err(format!("there is no call number {row}").into()),
        };
        let refuse = |why: &str| {
            let (table, name) = (call.table(), call.name);
            Err(Error::new(format!("{table}.{name}: {why}")))
        };
        match call.run {
            Run::Ask(_) => call.ask(cx, args),
            Run::Do(_) if self.showing.get() => {
                refuse("`ui` only shows the game and cannot change it; call this in `tick`")
            }
            Run::Do(_) => self.command(cx, call, args),
            Run::Panel(_) | Run::Show(_) if !self.showing.get() => {
                refuse("only the handler `ui` can show something")
            }
            Run::Panel(_) if self.open.get() => refuse("a panel cannot be inside another"),
            Run::Panel(_) => {
                let place = call.place(args)?;
                if self.is_full() {
                    return refuse("too much is shown");
                }
                self.panels.borrow_mut().push((place, Vec::new()));
                self.open.set(true);
                Ok(CallValue::Nothing)
            }
            Run::Show(_) if !self.open.get() => {
                refuse("it has to be in a panel: ui.panel(\"top\", function() ... end)")
            }
            Run::Show(_) => {
                let long = |arg: &CallValue| matches!(arg, CallValue::Text(text) if text.len() > MAX_SHOWN_TEXT);
                if args.iter().any(long) {
                    return refuse(&format!("a text is longer than {MAX_SHOWN_TEXT} bytes"));
                }
                let item = call.shown(args)?;
                if self.is_full() {
                    return refuse("too much is shown");
                }
                if let Some((_, items)) = self.panels.borrow_mut().last_mut() {
                    items.push(item);
                }
                Ok(CallValue::Nothing)
            }
        }
    }

    fn is_full(&self) -> bool {
        let panels = self.panels.borrow();
        let items: usize = panels.iter().map(|(_, items)| items.len()).sum();
        panels.len() + items >= MAX_SHOWN
    }

    /// A call that changes something. The names of the timers are kept here, as the engine
    /// has none.
    fn command(&self, cx: &mut Tick, call: &Call, args: &[CallValue]) -> Result<CallValue, Error> {
        let mut timers = self.timers.borrow_mut();
        match (call.name, args) {
            ("start_timer", [_, rest @ ..]) => {
                let name = match rest.first() {
                    Some(CallValue::Text(name)) => Some(name.clone()),
                    _ => None,
                };
                let failed = |why: String| Err(Error::new(format!("game.start_timer: {why}")));
                if name.as_ref().is_some_and(|n| n.len() > MAX_TIMER_NAME) {
                    return failed(format!("the name is longer than {MAX_TIMER_NAME} bytes"));
                }
                if timers.len() == MAX_TIMERS {
                    return failed(format!("there are {MAX_TIMERS} timers already"));
                }
                let timer = call.call(cx, args)?;
                if let CallValue::Id(Sort::Timer, number) = timer {
                    timers.insert(number, name);
                }
                return Ok(timer);
            }
            ("stop_timer", [CallValue::Id(Sort::Timer, number)]) => {
                timers.remove(number);
            }
            _ => {}
        }
        call.call(cx, args)
    }
}

impl Game for ScriptGame {
    fn load(&mut self, cx: &mut Setup) -> Result<(), Error> {
        if let Some(level) = &self.level {
            // The window stays open, as for an error of the script.
            self.level_error = cx.level(level).err().map(|error| error.to_string());
        }
        Ok(())
    }

    /// Every try gets a new machine, so that a restart is the same as a first run.
    fn start(&mut self, cx: &mut Tick) {
        self.loaded = None;
        self.stopped = None;
        self.begun = false;
        self.had_mouse = false;
        self.pace = Pace::default();
        self.events.clear();
        self.timers.clear();
        self.panels.clear();
        if std::mem::take(&mut self.stay_paused) {
            cx.pause(true);
        }
        if let Some(why) = self.level_error.clone() {
            return self.stop(why);
        }
        let mut files = std::mem::take(&mut self.files);
        let loaded = self.machine(&mut files);
        self.files = files;
        match loaded {
            Ok(loaded) => self.loaded = Some(loaded),
            Err(why) => return self.stop(why),
        }
        self.run(cx, "start");
        self.begun = self.stopped.is_none();
    }

    /// Looks at all the files that the script is from, whatever their names are: what counts
    /// is whether their texts are others. A stopped script is tried again after every save, as
    /// what it lacked may have been something else than its file.
    fn files_changed(&mut self, cx: &mut Tick, _files: &[PathBuf]) {
        if self.level_error.is_some() {
            return;
        }
        let newest = self.refused.as_ref().map_or(&self.files, |r| &r.files);
        let Some(mut files) = newest.changed(self.stopped.is_some()) else {
            return;
        };
        let (machine, script) = match self.machine(&mut files) {
            Ok(loaded) => loaded,
            Err(why) => return self.refuse(files, why),
        };
        let name = files.main().to_string();
        self.files = files;
        self.refused = None;
        if self.hand_over(machine, script) {
            if std::mem::take(&mut self.had_mouse) {
                cx.capture_mouse(true);
            }
            log::info(SOURCE, format_args!("{name} was taken over"));
        } else {
            log::info(
                SOURCE,
                format_args!("{name} was taken over; the level begins again"),
            );
            self.stay_paused = cx.paused();
            cx.restart_level();
        }
    }

    /// They wait for `tick`, which comes right after them, so that the script is lent the
    /// engine once in a step.
    fn event(&mut self, _cx: &mut Tick, event: Event) {
        self.events.push(event);
    }

    fn tick(&mut self, cx: &mut Tick) {
        self.run(cx, "tick");
    }

    fn paused_tick(&mut self, cx: &mut Tick) {
        self.run(cx, "paused_tick");
    }

    fn ui(&self, cx: &mut Ui) {
        for (place, items) in &self.panels {
            cx.panel(*place, |panel| {
                items.iter().for_each(|item| item.show(panel));
            });
        }
        let refused = self.refused();
        let (what, why, now) = match (&self.stopped, refused) {
            (None, None) => return,
            (Some(why), None) if self.level_error.is_some() => (
                "The script has stopped:",
                why.as_str(),
                "Correct this and start the program again.",
            ),
            (Some(why), None) => (
                "The script has stopped:",
                why.as_str(),
                "Correct the file and save it, and the script goes on.",
            ),
            (Some(_), Some(why)) => (
                "The script has stopped, and the saved file has a mistake:",
                why,
                "Correct the file and save it, and the script goes on.",
            ),
            (None, Some(why)) => (
                "The saved file has a mistake. The game goes on with the script from before.",
                why,
                "Correct the file and save it again.",
            ),
        };
        cx.panel(Place::Bottom, |panel| {
            panel.text(what);
            lines(why, PANEL_WIDTH).for_each(|line| panel.text(line));
            panel.text(now);
        });
    }
}

/// `text` in lines of at most `width` letters, broken at spaces where there are some.
fn lines(text: &str, width: usize) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let end = rest
            .char_indices()
            .nth(width)
            .map_or(rest.len(), |(end, _)| end);
        let space = rest[..end].rfind(' ').filter(|&at| at > 0);
        let end = if end == rest.len() {
            end
        } else {
            space.unwrap_or(end)
        };
        let line = &rest[..end];
        rest = rest[end..].trim_start();
        Some(line)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_error_is_broken_into_lines() {
        let all = |text, width| lines(text, width).collect::<Vec<_>>();
        assert_eq!(all("one two three", 8), ["one two", "three"]);
        assert_eq!(all("one", 3), ["one"]);
        assert_eq!(all("", 3), [""; 0]);
        // Without a space, and with letters of more than one byte.
        assert_eq!(all("\u{444}\u{444}\u{444}\u{444}\u{444}", 2).len(), 3);
        assert_eq!(all(" abcdef", 3), [" ab", "cde", "f"]);
    }
}
