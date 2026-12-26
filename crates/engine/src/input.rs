//! Held keys and named actions. A program binds its action names to keys once; what it
//! then reads are the names, never key codes. An action is down while any of its keys is
//! held, and an axis is a pair of actions.
//!
//! Ctrl is also tracked as a modifier: how long it has been down, unless it was used for a
//! shortcut, so that a program can give a held Ctrl a meaning of its own.

pub use winit::event::MouseButton;
pub use winit::keyboard::KeyCode;

/// A named action and the keys that hold it.
#[derive(Clone, Copy, Debug)]
pub struct Binding {
    pub action: &'static str,
    pub keys: &'static [KeyCode],
}

impl Binding {
    pub const fn new(action: &'static str, keys: &'static [KeyCode]) -> Self {
        Self { action, keys }
    }
}

/// The keys held right now, read through the program's actions.
#[derive(Clone, Debug, Default)]
pub struct Input {
    bindings: &'static [Binding],
    held: Vec<KeyCode>,
    /// How long Ctrl has been down, in seconds.
    ctrl_time: f32,
    /// Ctrl was used for a shortcut; it does not count as held alone until it is released.
    ctrl_chord: bool,
    /// The mouse buttons that are held, by `button_bit`.
    buttons: u8,
}

/// The place of a button in `Input::buttons`; 0 for one that nothing here uses.
fn button_bit(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Right => 2,
        MouseButton::Middle => 4,
        _ => 0,
    }
}

impl Input {
    pub fn new(bindings: &'static [Binding]) -> Self {
        Self {
            bindings,
            // More than the fingers hold, so that pressing a key never allocates.
            held: Vec::with_capacity(32),
            ..Self::default()
        }
    }

    /// Records a press or release of a physical key.
    pub fn set(&mut self, key: KeyCode, pressed: bool) {
        if !pressed {
            self.held.retain(|&held| held != key);
        } else if !self.held.contains(&key) {
            self.held.push(key);
        }
        if !self.ctrl() {
            self.ctrl_time = 0.0;
            self.ctrl_chord = false;
        }
    }

    /// Whether this key is held.
    pub(crate) fn held(&self, key: KeyCode) -> bool {
        self.held.contains(&key)
    }

    /// Releases everything.
    pub fn clear(&mut self) {
        self.held.clear();
        self.ctrl_time = 0.0;
        self.ctrl_chord = false;
        self.buttons = 0;
    }

    /// Records a press or release of a mouse button.
    pub(crate) fn set_button(&mut self, button: MouseButton, pressed: bool) {
        if pressed {
            self.buttons |= button_bit(button);
        } else {
            self.buttons &= !button_bit(button);
        }
    }

    /// Whether this mouse button is held.
    pub(crate) fn button_held(&self, button: MouseButton) -> bool {
        self.buttons & button_bit(button) != 0
    }

    /// Whether the mouse button that turns the camera (the right one) is held.
    pub fn looking(&self) -> bool {
        self.button_held(MouseButton::Right)
    }

    /// Counts the time of a frame towards the time Ctrl has been down.
    pub fn advance(&mut self, seconds: f32) {
        if self.ctrl() {
            self.ctrl_time += seconds;
        }
    }

    /// Whether any key of `action` is held. An unknown name is never down.
    pub fn down(&self, action: &str) -> bool {
        self.bindings
            .iter()
            .filter(|binding| binding.action == action)
            .any(|binding| binding.keys.iter().any(|key| self.held.contains(key)))
    }

    /// -1 with `negative` down, 1 with `positive` down, 0 with both or neither.
    pub fn axis(&self, negative: &str, positive: &str) -> f32 {
        f32::from(i8::from(self.down(positive)) - i8::from(self.down(negative)))
    }

    /// Whether a Ctrl key is held.
    pub fn ctrl(&self) -> bool {
        self.held
            .iter()
            .any(|key| matches!(key, KeyCode::ControlLeft | KeyCode::ControlRight))
    }

    /// Whether a Shift key is held.
    pub fn shift(&self) -> bool {
        self.held
            .iter()
            .any(|key| matches!(key, KeyCode::ShiftLeft | KeyCode::ShiftRight))
    }

    /// Marks the held Ctrl as part of a shortcut, until it is released.
    #[cfg(any(test, feature = "editor"))]
    pub(crate) fn use_ctrl(&mut self) {
        self.ctrl_chord = true;
    }

    /// How long Ctrl has been down by itself; `None` if it is up or serves a shortcut.
    pub fn ctrl_alone_for(&self) -> Option<f32> {
        (self.ctrl() && !self.ctrl_chord).then_some(self.ctrl_time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BINDINGS: &[Binding] = &[
        Binding {
            action: "left",
            keys: &[KeyCode::KeyA, KeyCode::ArrowLeft],
        },
        Binding {
            action: "right",
            keys: &[KeyCode::KeyD],
        },
    ];

    #[test]
    fn an_action_is_down_while_any_of_its_keys_is_held() {
        let mut input = Input::new(BINDINGS);
        input.set(KeyCode::KeyA, true);
        input.set(KeyCode::KeyA, true);
        input.set(KeyCode::ArrowLeft, true);
        input.set(KeyCode::KeyA, false);
        assert!(input.down("left"));
        assert!(!input.down("right") && !input.down("jump"));
        assert_eq!(input.axis("left", "right"), -1.0);
        input.set(KeyCode::KeyD, true);
        assert_eq!(input.axis("left", "right"), 0.0);
        input.set(KeyCode::ArrowLeft, false);
        assert_eq!(input.axis("left", "right"), 1.0);
        input.clear();
        assert_eq!(input.axis("left", "right"), 0.0);
    }

    #[test]
    fn mouse_buttons_are_held_until_they_are_let_go() {
        let mut input = Input::new(&[]);
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Back] {
            input.set_button(button, true);
        }
        assert!(input.button_held(MouseButton::Left) && input.looking());
        assert!(!input.button_held(MouseButton::Middle) && !input.button_held(MouseButton::Back));
        input.set_button(MouseButton::Right, false);
        assert!(input.button_held(MouseButton::Left) && !input.looking());
        input.clear();
        assert!(!input.button_held(MouseButton::Left));
    }

    #[test]
    fn ctrl_counts_until_it_serves_a_shortcut() {
        let mut input = Input::new(&[]);
        assert_eq!(input.ctrl_alone_for(), None);
        input.set(KeyCode::ControlLeft, true);
        input.set(KeyCode::ControlRight, true);
        input.advance(0.5);
        input.set(KeyCode::ControlLeft, false);
        assert_eq!(input.ctrl_alone_for(), Some(0.5));
        input.use_ctrl();
        assert_eq!(input.ctrl_alone_for(), None);
        input.set(KeyCode::ControlRight, false);
        input.set(KeyCode::ControlRight, true);
        assert_eq!(input.ctrl_alone_for(), Some(0.0));
    }
}
