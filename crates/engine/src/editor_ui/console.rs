//! The console: the lines of the engine's log, filtered by level and by a search, and the
//! button that opens it. While it is closed and nothing is logged it makes no text.

use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Mutex;

use egui::{Button, Label, RichText, ScrollArea, Stroke, TextEdit, TextStyle, Ui};

use super::theme;
use crate::log::{self, Level, Log};

/// The levels, in the order of their switches.
const LEVELS: [(Level, &str); 3] = [
    (Level::Error, "Errors"),
    (Level::Warning, "Warnings"),
    (Level::Info, "Info"),
];

#[derive(Debug)]
pub(super) struct Console {
    /// Which levels are listed, in the order of `Level`.
    levels: [bool; 3],
    search: String,
    /// Places in the log of the lines that pass, made for `made`, `made_levels` and
    /// `made_search`.
    shown: Vec<usize>,
    made: Option<u64>,
    made_levels: [bool; 3],
    made_search: String,
    /// The text of the button, for the errors and warnings of `counted`.
    button: String,
    counted: Option<(usize, usize)>,
}

impl Default for Console {
    fn default() -> Self {
        Self {
            levels: [true; 3],
            search: String::new(),
            shown: Vec::new(),
            made: None,
            made_levels: [true; 3],
            made_search: String::new(),
            button: String::new(),
            counted: None,
        }
    }
}

impl Console {
    /// The button that opens and closes the console, with the error and warning counts.
    /// `open` is whether it shows now. Returns whether it was clicked.
    pub(super) fn button(&mut self, ui: &mut Ui, log: &Mutex<Log>, open: bool) -> bool {
        let counts = {
            let log = log::lock(log);
            (log.lines_of(Level::Error), log.lines_of(Level::Warning))
        };
        if self.counted != Some(counts) {
            self.counted = Some(counts);
            button_text(&mut self.button, counts);
        }
        let theme = theme::of(ui.ctx());
        let color = if counts.0 > 0 {
            theme.error
        } else if counts.1 > 0 {
            theme.warning
        } else {
            theme.text
        };
        let mut button = Button::new(RichText::new(self.button.as_str()).color(color));
        if open {
            button = button.stroke(Stroke::new(1.0, theme.accent));
        }
        ui.add(button).on_hover_text("Console (`)").clicked()
    }

    /// The switches and the list. Fills the height it is given.
    pub(super) fn show(&mut self, ui: &mut Ui, log: &Mutex<Log>, clear_on_play: &mut bool) {
        let theme = theme::of(ui.ctx());
        // egui may log through the `log` crate, which comes back to this lock: it is never
        // held while egui is called.
        let counts = {
            let log = log::lock(log);
            LEVELS.map(|(level, _)| log.lines_of(level))
        };
        ui.horizontal_wrapped(|ui| {
            for ((level, name), count) in LEVELS.into_iter().zip(counts) {
                let text = format!("{name} {count}");
                ui.toggle_value(&mut self.levels[level as usize], text);
            }
            let search = TextEdit::singleline(&mut self.search)
                .hint_text("Search log")
                .desired_width(120.0);
            ui.add(search);
            if ui.button("Copy").clicked() {
                let text = {
                    let log = log::lock(log);
                    self.filter(&log);
                    self.copied(&log)
                };
                ui.ctx().copy_text(text);
            }
            if ui.button("Clear").clicked() {
                log::lock(log).clear();
            }
            ui.checkbox(clear_on_play, "Clear on play");
        });
        self.filter(&log::lock(log));
        let height = ui.text_style_height(&TextStyle::Body);
        ScrollArea::vertical()
            .id_salt("editor console lines")
            .auto_shrink(false)
            .stick_to_bottom(true)
            .show_rows(ui, height, self.shown.len(), |ui, rows| {
                let lines = self.lines(&log::lock(log), rows);
                for (level, line) in lines {
                    let color = match level {
                        Level::Error => theme.error,
                        Level::Warning => theme.warning,
                        Level::Info => theme.text,
                    };
                    // One row, whatever the text; the whole of it shows on hover.
                    ui.add(Label::new(RichText::new(line).color(color)).truncate());
                }
            });
    }

    /// The listed lines in `rows`, as they are shown. Another thread may have logged since
    /// the rows were counted, so the list is brought up to date and may be shorter.
    fn lines(&mut self, log: &Log, rows: Range<usize>) -> Vec<(Level, String)> {
        self.filter(log);
        let end = rows.end.min(self.shown.len());
        let places = &self.shown[rows.start.min(end)..end];
        let lines = places.iter().map(|&place| {
            let entry = &log.entries()[place];
            let mut line = String::new();
            if entry.count > 1 {
                let _ = write!(line, "×{}  ", entry.count);
            }
            let _ = write!(line, "[{}] {}", entry.source, entry.text);
            (entry.level, line)
        });
        lines.collect()
    }

    /// Brings `shown` up to date.
    fn filter(&mut self, log: &Log) {
        if self.made == Some(log.revision())
            && self.made_levels == self.levels
            && self.made_search == self.search
        {
            return;
        }
        self.made = Some(log.revision());
        self.made_levels = self.levels;
        self.made_search.clone_from(&self.search);
        self.shown.clear();
        let passes = log.entries().iter().enumerate().filter(|(_, entry)| {
            self.levels[entry.level as usize]
                && (contains(&entry.text, &self.search) || contains(entry.source, &self.search))
        });
        self.shown.extend(passes.map(|(place, _)| place));
    }

    /// The listed lines as text.
    fn copied(&self, log: &Log) -> String {
        let mut text = String::new();
        for &place in &self.shown {
            let entry = &log.entries()[place];
            let word = entry.level.word();
            let _ = write!(text, "{word}: [{}] {}", entry.source, entry.text);
            if entry.count > 1 {
                let _ = write!(text, " (x{})", entry.count);
            }
            text.push('\n');
        }
        text
    }
}

fn button_text(text: &mut String, (errors, warnings): (usize, usize)) {
    text.clear();
    text.push_str("Console");
    if errors > 0 {
        let _ = write!(text, " · {errors} err");
    }
    if warnings > 0 {
        let _ = write!(text, " · {warnings} warn");
    }
}

/// Whether `text` has `part` in it, not minding capitals.
pub(super) fn contains(text: &str, part: &str) -> bool {
    let lower = |c: char| c.to_lowercase();
    part.is_empty()
        || text.char_indices().any(|(at, _)| {
            let mut rest = text[at..].chars().flat_map(lower);
            part.chars().flat_map(lower).all(|c| rest.next() == Some(c))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_log() -> Log {
        let mut log = Log::new(10);
        log.push(Level::Info, "window", "Ready".to_string());
        log.push(Level::Warning, "scene", "an unknown kind".to_string());
        log.push(Level::Error, "audio", "no output".to_string());
        log.push(Level::Error, "audio", "no output".to_string());
        log
    }

    #[test]
    fn the_levels_and_the_search_choose_the_lines() {
        let log = a_log();
        let mut console = Console::default();
        console.filter(&log);
        assert_eq!(console.shown, [0, 1, 2]);
        console.levels[Level::Info as usize] = false;
        console.filter(&log);
        assert_eq!(console.shown, [1, 2]);
        console.search = "UNKNOWN".to_string();
        console.filter(&log);
        assert_eq!(console.shown, [1]);
        // The source is searched too.
        console.search = "audio".to_string();
        console.filter(&log);
        assert_eq!(console.shown, [2]);
        assert_eq!(console.copied(&log), "error: [audio] no output (x2)\n");
        console.search = "nothing like it".to_string();
        console.filter(&log);
        assert!(console.shown.is_empty());
    }

    #[test]
    fn rows_past_the_end_of_the_list_are_left_out() {
        let mut log = a_log();
        let mut console = Console::default();
        let lines = console.lines(&log, 2..5);
        assert_eq!(lines, [(Level::Error, "×2  [audio] no output".to_string())]);
        log.clear();
        assert!(console.lines(&log, 2..5).is_empty());
    }

    #[test]
    fn the_button_names_what_went_wrong() {
        let mut text = String::new();
        button_text(&mut text, (0, 0));
        assert_eq!(text, "Console");
        button_text(&mut text, (2, 1));
        assert_eq!(text, "Console · 2 err · 1 warn");
    }
}
