//! What the players want, as named actions and as a movement of the mouse. A program binds
//! the names to keys and mouse buttons by their names; the game knows the actions only. In a
//! step a player's input is one small plain value of whole numbers, the same whether it comes
//! from keys, the mouse, a button of the game's UI or a test, so that it can be recorded or
//! sent.

use glam::Vec2;

use crate::input::{Input, KeyCode, MouseButton};

/// The most players of a game.
pub(super) const MAX_PLAYERS: usize = 4;
/// The most actions of a game: each is a bit of `Held`.
const MAX_ACTIONS: usize = 32;

/// One of the players.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlayerId(u8);

impl PlayerId {
    /// The player at the keyboard, and the only one there is with a window today.
    pub const FIRST: Self = Self(0);

    /// The player with this index, from 0 to 3. There is nothing to read of another one.
    pub const fn from_index(index: u8) -> Self {
        Self(index)
    }

    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// The view turns this far for one count of the mouse, in degrees. A mouse of 1000 counts an
/// inch turns it once around in 18 cm.
const DEGREES_PER_COUNT: f32 = 0.05;

/// The input of one player in one step. The actions are by index into `Actions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Held {
    pub(super) down: u32,
    /// Went down since the step before. Such an action is also `down`, however short it was.
    pub(super) pressed: u32,
    /// How far the mouse went since the step before, in its own counts: right, and down.
    pub(super) look: [i16; 2],
}

impl Held {
    /// `look` as the turn of a view in degrees: right, and up.
    pub(super) fn turn(&self) -> Vec2 {
        let [right, down] = self.look.map(f32::from);
        // 0 stays without a sign.
        Vec2::new(right, 0.0 - down) * DEGREES_PER_COUNT
    }

    /// The other way round, to the next count.
    pub(super) fn counts(right: f32, up: f32) -> [i16; 2] {
        // A cast keeps to the limits and takes what is no number for 0.
        [right, 0.0 - up].map(|degrees| (degrees / DEGREES_PER_COUNT).round() as i16)
    }
}

/// The movement of a mouse that no step has had yet. It comes in frames and in numbers with a
/// fraction on some systems; a step gets whole counts.
#[derive(Debug, Default)]
pub(super) struct Moved([f64; 2]);

impl Moved {
    pub(super) fn add(&mut self, x: f64, y: f64) {
        if x.is_finite() && y.is_finite() {
            self.0[0] += x;
            self.0[1] += y;
        }
    }

    /// The whole counts, for the next step; the fractions stay for the one after. What is more
    /// than a step can have, which no hand does, is lost.
    pub(super) fn take(&mut self) -> [i16; 2] {
        self.0.each_mut().map(|moved| {
            // Not `round`, which would turn a rest of a half into one count to and fro for ever.
            let counts = moved.trunc();
            *moved -= counts;
            counts as i16
        })
    }
}

/// The input of one step.
pub(super) type Players = [Held; MAX_PLAYERS];

struct Action {
    name: String,
    keys: Vec<KeyCode>,
    buttons: Vec<MouseButton>,
}

/// The names of a game's actions and their keys.
#[derive(Default)]
pub(super) struct Actions(Vec<Action>);

impl Actions {
    /// Adds an action, which may have no keys (a button of the UI).
    pub(super) fn add(&mut self, name: &str, keys: &[&str]) -> Result<(), String> {
        if name.is_empty() {
            return Err("an action has no name".to_string());
        }
        if self.bit(name) != 0 {
            return Err(format!("there are two actions \"{name}\""));
        }
        if self.0.len() == MAX_ACTIONS {
            return Err(format!("more than {MAX_ACTIONS} actions"));
        }
        let mut codes = Vec::new();
        let mut buttons = Vec::new();
        for key in keys {
            if let Some((_, button)) = BUTTONS.iter().find(|(known, _)| known == key) {
                buttons.push(*button);
                continue;
            }
            let found = KEYS.iter().find(|(known, _)| known == key);
            let (_, of_key) = found.ok_or_else(|| {
                format!("action \"{name}\": there is no key \"{key}\"; the keys are {KEY_NAMES}")
            })?;
            codes.extend_from_slice(of_key);
        }
        self.0.push(Action {
            name: name.to_string(),
            keys: codes,
            buttons,
        });
        Ok(())
    }

    /// The bit of an action in `Held`; 0 if there is no such action.
    pub(super) fn bit(&self, name: &str) -> u32 {
        let found = self.0.iter().position(|action| action.name == name);
        found.map_or(0, |index| 1 << index)
    }

    /// The actions whose keys or mouse buttons are held.
    pub(super) fn held(&self, input: &Input) -> u32 {
        self.bits(|action| {
            action.keys.iter().any(|&key| input.held(key))
                || action.buttons.iter().any(|&b| input.button_held(b))
        })
    }

    /// The actions of a key.
    pub(super) fn of_key(&self, key: KeyCode) -> u32 {
        self.bits(|action| action.keys.contains(&key))
    }

    /// The actions of a mouse button.
    pub(super) fn of_button(&self, button: MouseButton) -> u32 {
        self.bits(|action| action.buttons.contains(&button))
    }

    fn bits(&self, on: impl Fn(&Action) -> bool) -> u32 {
        let on = self.0.iter().enumerate().filter(|(_, action)| on(action));
        on.fold(0, |bits, (index, _)| bits | 1 << index)
    }
}

/// `KEYS` and `BUTTONS` for the reader of an error.
const KEY_NAMES: &str = "A to Z, 0 to 9, Up, Down, Left, Right, Space, Enter, Tab, Backspace, \
                         Shift, Ctrl, MouseLeft, MouseRight and MouseMiddle";

/// The names of the mouse buttons, which hold an action as keys do.
const BUTTONS: &[(&str, MouseButton)] = &[
    ("MouseLeft", MouseButton::Left),
    ("MouseRight", MouseButton::Right),
    ("MouseMiddle", MouseButton::Middle),
];

/// The names of the keys. Escape is not among them, because it closes the window, nor is F1,
/// which opens the editor.
const KEYS: &[(&str, &[KeyCode])] = &[
    ("A", &[KeyCode::KeyA]),
    ("B", &[KeyCode::KeyB]),
    ("C", &[KeyCode::KeyC]),
    ("D", &[KeyCode::KeyD]),
    ("E", &[KeyCode::KeyE]),
    ("F", &[KeyCode::KeyF]),
    ("G", &[KeyCode::KeyG]),
    ("H", &[KeyCode::KeyH]),
    ("I", &[KeyCode::KeyI]),
    ("J", &[KeyCode::KeyJ]),
    ("K", &[KeyCode::KeyK]),
    ("L", &[KeyCode::KeyL]),
    ("M", &[KeyCode::KeyM]),
    ("N", &[KeyCode::KeyN]),
    ("O", &[KeyCode::KeyO]),
    ("P", &[KeyCode::KeyP]),
    ("Q", &[KeyCode::KeyQ]),
    ("R", &[KeyCode::KeyR]),
    ("S", &[KeyCode::KeyS]),
    ("T", &[KeyCode::KeyT]),
    ("U", &[KeyCode::KeyU]),
    ("V", &[KeyCode::KeyV]),
    ("W", &[KeyCode::KeyW]),
    ("X", &[KeyCode::KeyX]),
    ("Y", &[KeyCode::KeyY]),
    ("Z", &[KeyCode::KeyZ]),
    ("0", &[KeyCode::Digit0, KeyCode::Numpad0]),
    ("1", &[KeyCode::Digit1, KeyCode::Numpad1]),
    ("2", &[KeyCode::Digit2, KeyCode::Numpad2]),
    ("3", &[KeyCode::Digit3, KeyCode::Numpad3]),
    ("4", &[KeyCode::Digit4, KeyCode::Numpad4]),
    ("5", &[KeyCode::Digit5, KeyCode::Numpad5]),
    ("6", &[KeyCode::Digit6, KeyCode::Numpad6]),
    ("7", &[KeyCode::Digit7, KeyCode::Numpad7]),
    ("8", &[KeyCode::Digit8, KeyCode::Numpad8]),
    ("9", &[KeyCode::Digit9, KeyCode::Numpad9]),
    ("Up", &[KeyCode::ArrowUp]),
    ("Down", &[KeyCode::ArrowDown]),
    ("Left", &[KeyCode::ArrowLeft]),
    ("Right", &[KeyCode::ArrowRight]),
    ("Space", &[KeyCode::Space]),
    ("Enter", &[KeyCode::Enter, KeyCode::NumpadEnter]),
    ("Tab", &[KeyCode::Tab]),
    ("Backspace", &[KeyCode::Backspace]),
    ("Shift", &[KeyCode::ShiftLeft, KeyCode::ShiftRight]),
    ("Ctrl", &[KeyCode::ControlLeft, KeyCode::ControlRight]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_is_held_by_any_of_its_keys() {
        let mut actions = Actions::default();
        actions.add("go", &["W", "Up"]).expect("good");
        actions.add("stop", &["Space"]).expect("good");
        actions.add("again", &[]).expect("a button");
        assert_eq!([1, 2, 4], ["go", "stop", "again"].map(|a| actions.bit(a)));
        let mut input = Input::default();
        input.set(KeyCode::ArrowUp, true);
        input.set(KeyCode::KeyQ, true);
        assert_eq!(actions.held(&input), 1);
        assert_eq!(actions.of_key(KeyCode::Space), 2);
        assert_eq!((actions.bit("fly"), actions.of_key(KeyCode::KeyQ)), (0, 0));
    }

    #[test]
    fn a_mouse_button_holds_an_action_as_a_key_does() {
        let mut actions = Actions::default();
        actions.add("shoot", &["MouseLeft", "Ctrl"]).expect("good");
        actions.add("aim", &["MouseRight"]).expect("good");
        let mut input = Input::default();
        input.set_button(MouseButton::Left, true);
        assert_eq!(actions.held(&input), 1);
        input.set_button(MouseButton::Left, false);
        input.set(KeyCode::ControlLeft, true);
        assert_eq!(actions.held(&input), 1);
        assert_eq!(actions.of_button(MouseButton::Right), 2);
        assert_eq!(actions.of_button(MouseButton::Middle), 0);
    }

    #[test]
    fn a_movement_comes_in_whole_counts_and_none_is_lost() {
        let mut moved = Moved::default();
        let mut sum = [0; 2];
        for _ in 0..10 {
            moved.add(0.25, -1.5);
            moved.add(f64::NAN, 1.0);
            let step = moved.take();
            sum = [sum[0] + step[0], sum[1] + step[1]];
        }
        assert_eq!(sum, [2, -15]);
        // The rest of a half waits.
        assert_eq!((moved.take(), moved.take()), ([0; 2], [0; 2]));
        moved.add(1.0e9, -1.0e9);
        assert_eq!(moved.take(), [i16::MAX, i16::MIN]);
        assert_eq!(moved.take(), [0, 0]);
    }

    #[test]
    fn right_and_up_are_positive_turns() {
        let look = Held::counts(10.0, 2.5);
        assert_eq!(look, [200, -50]);
        let held = Held {
            look,
            ..Held::default()
        };
        assert_eq!(held.turn(), Vec2::new(10.0, 2.5));
        assert_eq!(Held::counts(f32::NAN, -1.0e9), [0, i16::MAX]);
        let still = Held::default().turn();
        assert!(still.x.is_sign_positive() && still.y.is_sign_positive());
    }

    #[test]
    fn wrong_actions_are_errors() {
        let mut actions = Actions::default();
        actions.add("go", &["W"]).expect("good");
        assert!(actions.add("go", &["Up"]).is_err());
        assert!(actions.add("", &["Up"]).is_err());
        let error = actions.add("stop", &["Brake"]).expect_err("no such key");
        assert!(error.contains("stop") && error.contains("Brake"), "{error}");
        for index in 1..MAX_ACTIONS {
            actions
                .add(&format!("{index}"), &[])
                .expect("there is room");
        }
        assert!(actions.add("last", &[]).is_err());
    }
}
