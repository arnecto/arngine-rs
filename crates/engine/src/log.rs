//! The engine's log. Every line goes to stderr as `level: text`, and into a bounded buffer
//! that the editor's console shows. A line that says the same as the newest one (level,
//! source and text) only raises that one's count. Any thread may log.

use std::collections::VecDeque;
use std::fmt::Display;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// How many lines are kept; the oldest is dropped for a newer one.
const CAPACITY: usize = 1000;

/// What the program logs to.
pub(crate) static LOG: Mutex<Log> = Mutex::new(Log::new(CAPACITY));

/// How serious a line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    Info,
    Warning,
    Error,
}

impl Level {
    /// The word before the text.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Debug)]
pub(crate) struct Entry {
    pub level: Level,
    /// The part of the program that says it.
    pub source: &'static str,
    pub text: String,
    /// How often in a row it was said.
    pub count: u32,
    /// Its place in the order of everything logged; a repeat moves it on.
    number: u64,
}

/// The kept lines.
#[derive(Debug)]
pub(crate) struct Log {
    entries: VecDeque<Entry>,
    capacity: usize,
    /// The number of the newest line ever logged.
    number: u64,
    /// Changes when a line comes or goes, not when one is repeated.
    revision: u64,
    /// Kept lines of each level, in the order of `Level`.
    lines: [usize; 3],
}

impl Log {
    pub(crate) const fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            capacity,
            number: 0,
            revision: 0,
            lines: [0; 3],
        }
    }

    pub(crate) fn push(&mut self, level: Level, source: &'static str, text: String) {
        self.number += 1;
        if let Some(last) = self.entries.back_mut()
            && last.level == level
            && last.source == source
            && last.text == text
        {
            last.count = last.count.saturating_add(1);
            last.number = self.number;
            return;
        }
        while self.entries.len() >= self.capacity.max(1) {
            self.drop_oldest();
        }
        self.entries.push_back(Entry {
            level,
            source,
            text,
            count: 1,
            number: self.number,
        });
        self.lines[level as usize] += 1;
        self.revision += 1;
    }

    fn drop_oldest(&mut self) {
        if let Some(old) = self.entries.pop_front() {
            self.lines[old.level as usize] -= 1;
            self.revision += 1;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.lines = [0; 3];
        self.revision += 1;
    }

    /// Drops what was logged up to the line numbered `number` (see `newest`).
    pub(crate) fn remove_through(&mut self, number: u64) {
        while self.entries.front().is_some_and(|e| e.number <= number) {
            self.drop_oldest();
        }
    }

    /// The number of the newest line logged so far.
    pub(crate) fn newest(&self) -> u64 {
        self.number
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// How many kept lines are of `level`.
    pub(crate) fn lines_of(&self, level: Level) -> usize {
        self.lines[level as usize]
    }

    /// The kept lines, oldest first.
    pub(crate) fn entries(&self) -> &VecDeque<Entry> {
        &self.entries
    }
}

/// The lines of `log`. A panic of a thread that held them does not stop the logging.
pub(crate) fn lock(log: &Mutex<Log>) -> MutexGuard<'_, Log> {
    log.lock().unwrap_or_else(PoisonError::into_inner)
}

fn write(level: Level, source: &'static str, text: impl Display) {
    let text = text.to_string();
    eprintln!("{}: {text}", level.word());
    lock(&LOG).push(level, source, text);
}

pub fn info(source: &'static str, text: impl Display) {
    write(Level::Info, source, text);
}

pub fn warning(source: &'static str, text: impl Display) {
    write(Level::Warning, source, text);
}

pub fn error(source: &'static str, text: impl Display) {
    write(Level::Error, source, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(log: &Log) -> Vec<(&str, u32)> {
        let entries = log.entries().iter();
        entries.map(|e| (e.text.as_str(), e.count)).collect()
    }

    #[test]
    fn a_repeated_line_only_raises_its_count() {
        let mut log = Log::new(10);
        for _ in 0..3 {
            log.push(Level::Error, "scene", "a".to_string());
        }
        let revision = log.revision();
        log.push(Level::Error, "scene", "a".to_string());
        assert_eq!(log.revision(), revision);
        assert_eq!(texts(&log), [("a", 4)]);
        // Another level or source, or a line between, makes a new one.
        log.push(Level::Warning, "scene", "a".to_string());
        log.push(Level::Warning, "audio", "a".to_string());
        log.push(Level::Error, "scene", "a".to_string());
        assert_eq!(texts(&log), [("a", 4), ("a", 1), ("a", 1), ("a", 1)]);
        assert_eq!(log.lines_of(Level::Error), 2);
        assert_eq!(log.lines_of(Level::Warning), 2);
    }

    #[test]
    fn the_oldest_lines_make_room() {
        let mut log = Log::new(3);
        for n in 0..5 {
            let level = if n < 2 { Level::Error } else { Level::Info };
            log.push(level, "scene", n.to_string());
        }
        assert_eq!(texts(&log), [("2", 1), ("3", 1), ("4", 1)]);
        assert_eq!(log.lines_of(Level::Error), 0);
        assert_eq!(log.lines_of(Level::Info), 3);
        log.clear();
        assert_eq!(texts(&log), []);
        assert_eq!(log.lines_of(Level::Info), 0);
    }

    #[test]
    fn older_lines_can_be_removed_and_a_repeat_counts_as_new() {
        let mut log = Log::new(10);
        log.push(Level::Info, "scene", "old".to_string());
        log.push(Level::Info, "scene", "again".to_string());
        let mark = log.newest();
        log.push(Level::Info, "scene", "again".to_string());
        log.push(Level::Info, "scene", "new".to_string());
        log.remove_through(mark);
        assert_eq!(texts(&log), [("again", 2), ("new", 1)]);
    }

    #[test]
    fn a_poisoned_lock_still_logs() {
        static OWN: Mutex<Log> = Mutex::new(Log::new(4));
        let poisoned = std::thread::spawn(|| {
            let _held = lock(&OWN);
            panic!("poisons the lock");
        });
        assert!(poisoned.join().is_err());
        lock(&OWN).push(Level::Info, "scene", "after".to_string());
        assert_eq!(texts(&lock(&OWN)), [("after", 1)]);
    }
}
