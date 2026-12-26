//! Taking the mouse for the window and giving it back: while it is taken the cursor is hidden
//! and stays in the window, and only its movement counts.

use winit::window::{CursorGrabMode, Window};

use crate::log;

/// What can hold a cursor: the window, or a stand-in for the tests.
pub(crate) trait Cursor {
    fn hold(&self) -> Result<(), String>;

    fn release(&self);
}

impl Cursor for Window {
    fn hold(&self) -> Result<(), String> {
        // Confined and hidden, Windows keeps it in the middle of the window, so that no click
        // goes to another one. macOS knows only `Locked`.
        self.set_cursor_grab(CursorGrabMode::Confined)
            .or_else(|_| self.set_cursor_grab(CursorGrabMode::Locked))
            .map_err(|error| error.to_string())?;
        self.set_cursor_visible(false);
        Ok(())
    }

    fn release(&self) {
        // Neither can be helped if it fails; the cursor is shown in any case.
        if let Err(error) = self.set_cursor_grab(CursorGrabMode::None) {
            log::warning(
                "window",
                format_args!("cannot let go of the mouse: {error}"),
            );
        }
        self.set_cursor_visible(true);
    }
}

/// Whether the window has the mouse.
#[derive(Debug, Default)]
pub(crate) struct MouseCapture {
    held: bool,
    /// The system has refused it. It is not asked again until the wish ends.
    refused: bool,
}

impl MouseCapture {
    pub(crate) fn held(&self) -> bool {
        self.held
    }

    /// Takes the mouse or gives it back, if that is not so already; whether it did.
    pub(crate) fn set(&mut self, wanted: bool, cursor: &impl Cursor) -> bool {
        if !wanted {
            self.refused = false;
        }
        if wanted == self.held || self.refused {
            return false;
        }
        if wanted && let Err(error) = cursor.hold() {
            self.refused = true;
            cursor.release();
            log::warning(
                "window",
                format_args!("the mouse cannot be taken, so it does not turn the view: {error}"),
            );
            return false;
        }
        if !wanted {
            cursor.release();
        }
        self.held = wanted;
        true
    }

    /// The window has another size or place: the cursor is to be held where it is now.
    pub(crate) fn renew(&self, cursor: &impl Cursor) {
        if self.held && cursor.hold().is_err() {
            // The next change gives it back; it is still hidden and inside.
            log::warning(
                "window",
                "the mouse could not be held after a change of the window",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[derive(Default)]
    struct Fake {
        broken: bool,
        hidden: Cell<bool>,
        asked: Cell<u32>,
    }

    impl Cursor for Fake {
        fn hold(&self) -> Result<(), String> {
            self.asked.set(self.asked.get() + 1);
            // Like a system that fails half way.
            self.hidden.set(true);
            if self.broken {
                Err("no".to_string())
            } else {
                Ok(())
            }
        }

        fn release(&self) {
            self.hidden.set(false);
        }
    }

    #[test]
    fn it_is_taken_and_given_back_once() {
        let (cursor, mut capture) = (Fake::default(), MouseCapture::default());
        assert!(!capture.set(false, &cursor));
        assert!(capture.set(true, &cursor) && !capture.set(true, &cursor));
        assert!(capture.held() && cursor.hidden.get());
        assert_eq!(cursor.asked.get(), 1);
        capture.renew(&cursor);
        assert_eq!(cursor.asked.get(), 2);
        assert!(capture.set(false, &cursor) && !capture.set(false, &cursor));
        assert!(!capture.held() && !cursor.hidden.get());
        capture.renew(&cursor);
        assert_eq!(cursor.asked.get(), 2);
    }

    #[test]
    fn a_refused_mouse_stays_visible_and_is_asked_for_once_a_wish() {
        let (mut cursor, mut capture) = (Fake::default(), MouseCapture::default());
        cursor.broken = true;
        assert!(!capture.set(true, &cursor) && !capture.set(true, &cursor));
        assert!(!capture.held() && !cursor.hidden.get());
        assert_eq!(cursor.asked.get(), 1);
        cursor.broken = false;
        capture.set(false, &cursor);
        assert!(capture.set(true, &cursor));
    }
}
