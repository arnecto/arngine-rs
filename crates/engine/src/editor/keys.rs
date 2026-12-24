//! The keys of the editor, the same in every program: E, Enter, R, Backspace, Delete, C, the
//! arrows and Z, X, F, V in edit mode, and the Ctrl shortcuts. A program passes its key
//! presses to `press` and gives the keys that are left a meaning of its own. The tool keys
//! 1, 2, 3 and H belong to the panels (`editor_ui`), and flying to `fly_camera`.

use glam::Vec3;

use super::{Command, EditScene, Editor};
use crate::app::KeyPress;
use crate::input::{Input, KeyCode};
use crate::level::files::LevelFiles;
use crate::log;
use crate::object::Catalog;
use crate::sun::Sun;

/// A Ctrl shortcut of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    Undo,
    Redo,
    Save,
    Duplicate,
    Copy,
    Paste,
}

/// Ctrl+Z is undo, Ctrl+Y and Ctrl+Shift+Z are redo, Ctrl+S saves the scene file, Ctrl+D
/// duplicates the selection, Ctrl+C copies it and Ctrl+V pastes.
fn shortcut(key: KeyCode, ctrl: bool, shift: bool) -> Option<Shortcut> {
    if !ctrl {
        return None;
    }
    match key {
        KeyCode::KeyZ if shift => Some(Shortcut::Redo),
        KeyCode::KeyZ => Some(Shortcut::Undo),
        KeyCode::KeyY => Some(Shortcut::Redo),
        KeyCode::KeyS => Some(Shortcut::Save),
        KeyCode::KeyD => Some(Shortcut::Duplicate),
        KeyCode::KeyC => Some(Shortcut::Copy),
        KeyCode::KeyV => Some(Shortcut::Paste),
        _ => None,
    }
}

/// The editor command of a key.
fn command(key: KeyCode) -> Option<Command> {
    Some(match key {
        KeyCode::ArrowUp => Command::Raise,
        KeyCode::ArrowDown => Command::Lower,
        KeyCode::ArrowLeft => Command::YawLeft,
        KeyCode::ArrowRight => Command::YawRight,
        KeyCode::KeyZ => Command::RollLeft,
        KeyCode::KeyX => Command::RollRight,
        KeyCode::KeyF => Command::PitchUp,
        KeyCode::KeyV => Command::PitchDown,
        _ => return None,
    })
}

/// What the keys change.
pub struct Target<'a, S: EditScene> {
    pub editor: &'a mut Editor<S>,
    pub scene: &'a mut S,
    pub files: &'a mut LevelFiles<S>,
    /// `None` while there is no renderer: the shortcuts, which may change or save the sun, do
    /// nothing then.
    pub sun: Option<&'a mut Sun>,
    /// The point on the ground that the camera looks at, where Ctrl+V pastes.
    pub look: Vec3,
}

/// What `press` did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pressed {
    /// Nothing: the key is the program's.
    Unused,
    /// R put the scene back to its layout.
    Restarted,
    /// The status line may have changed.
    Used,
    /// C: the camera is to centre on this point. The status line may have changed.
    Centre(Vec3),
}

/// Handles a key press that the panels did not take.
pub fn press<S: EditScene>(target: Target<'_, S>, press: KeyPress, input: &mut Input) -> Pressed {
    let Target {
        editor,
        scene,
        files,
        sun,
        look,
    } = target;
    let KeyPress { key, repeat, .. } = press;
    if !press.pressed {
        return Pressed::Unused;
    }
    // With or without Ctrl.
    if key == KeyCode::KeyR && !repeat {
        editor.reset(scene);
        return Pressed::Restarted;
    }
    // Outside edit mode C and V keep their own meaning with Ctrl, too.
    let taken = shortcut(key, input.ctrl(), input.shift()).filter(|shortcut| {
        !matches!(shortcut, Shortcut::Copy | Shortcut::Paste) || editor.active()
    });
    if let Some(shortcut) = taken {
        input.use_ctrl();
        // These leave the sun alone.
        match shortcut {
            Shortcut::Duplicate | Shortcut::Copy | Shortcut::Paste => {
                if !editor.active() {
                    return Pressed::Unused;
                }
                match shortcut {
                    _ if repeat => {}
                    Shortcut::Duplicate => editor.duplicate(scene),
                    Shortcut::Copy => editor.copy(scene),
                    _ => editor.paste(scene, look),
                }
                return Pressed::Used;
            }
            Shortcut::Undo | Shortcut::Redo | Shortcut::Save => {}
        }
        let Some(sun) = sun else {
            return Pressed::Unused;
        };
        match shortcut {
            Shortcut::Undo => editor.undo(scene, sun),
            Shortcut::Redo => editor.redo(scene, sun),
            // Like the panel's Save button, which only edit mode shows.
            Shortcut::Save if editor.active() && !repeat => files.save(scene, *sun),
            Shortcut::Save => return Pressed::Unused,
            // Done above.
            Shortcut::Duplicate | Shortcut::Copy | Shortcut::Paste => {}
        }
        return Pressed::Used;
    }
    match key {
        KeyCode::Delete if !repeat => editor.delete(scene),
        KeyCode::KeyE if !repeat => {
            editor.toggle();
            if editor.active() {
                log::info(
                    "editor",
                    format_args!("edit mode; {}", help(scene.catalog())),
                );
            }
        }
        KeyCode::Enter | KeyCode::NumpadEnter if !repeat => {
            editor.start(scene);
            log::info("editor", format_args!("{}", editor.status(scene)));
        }
        KeyCode::Backspace if !repeat => editor.restore_default(scene),
        KeyCode::KeyC => return Pressed::Centre(editor.centre(scene)),
        // In run mode these keys are the program's.
        _ => match command(key).filter(|_| editor.active()) {
            Some(command) => editor.command(scene, command),
            None => return Pressed::Unused,
        },
    }
    Pressed::Used
}

/// For `App::holds_key`: the S of Ctrl+S and the D of Ctrl+D in edit mode must not fly the
/// camera; all other presses and every release are held, in every mode.
pub fn holds<S: EditScene>(editor: &Editor<S>, press: KeyPress, input: &Input) -> bool {
    let taken = press.pressed
        && matches!(
            shortcut(press.key, input.ctrl(), input.shift()),
            Some(Shortcut::Save | Shortcut::Duplicate)
        );
    !(taken && editor.active())
}

/// All keys of the editor in one line, with those the program adds, for the log.
pub fn help(catalog: &Catalog) -> String {
    let added = if catalog.keys.is_empty() { "" } else { ", " };
    format!(
        "E edit/resume, Enter start with launch, R restore edited layout, Backspace default \
         scene{added}{}; in edit mode: left click/drag select and move, Ctrl+click add or take out, drag from empty \
         space select by a box (Ctrl or Shift adds), H hide or show the \
         editor panels, 1/2/3 select, move and rotate tool (the gizmo drags along or round one \
         axis), Delete removes the selected {}, Ctrl+Z undo, Ctrl+Y or Ctrl+Shift+Z redo, \
         Ctrl+S save the scene file, \
         Ctrl+D duplicate, Ctrl+C copy, Ctrl+V paste where the camera looks, right click \
         for a menu of these; camera: W/A/S/D fly, Space up, Ctrl down, Shift faster, \
         right drag look, wheel forward/back, C centre on selection (Ctrl flies down only \
         with another flying key or the right button held); Up/Down height, \
         Left/Right yaw, Z/X roll, F/V pitch",
        catalog.keys, catalog.objects
    )
}

#[cfg(test)]
mod tests {
    use super::super::toy::{CATALOG, ROBOT, Toy};
    use super::*;

    /// The toy scene with its editor and file panel, which has no folder.
    struct Desk {
        editor: Editor<Toy>,
        scene: Toy,
        files: LevelFiles<Toy>,
        sun: Sun,
        input: Input,
    }

    impl Desk {
        fn new() -> Self {
            let (scene, sun) = (Toy::default(), Sun::default());
            Self {
                editor: Editor::default(),
                files: LevelFiles::new(None, None, &scene, sun),
                scene,
                sun,
                input: Input::default(),
            }
        }

        fn send(&mut self, key: KeyCode, repeat: bool) -> Pressed {
            let target = Target {
                editor: &mut self.editor,
                scene: &mut self.scene,
                files: &mut self.files,
                sun: Some(&mut self.sun),
                look: Vec3::new(20.0, 0.0, 20.0),
            };
            let key = KeyPress {
                key,
                pressed: true,
                repeat,
            };
            press(target, key, &mut self.input)
        }

        fn height(&self) -> f32 {
            let robot = self.scene.object(ROBOT).expect("the robot stays");
            robot.pose.position.y
        }
    }

    #[test]
    fn the_shortcuts_need_ctrl() {
        assert_eq!(shortcut(KeyCode::KeyZ, true, false), Some(Shortcut::Undo));
        assert_eq!(shortcut(KeyCode::KeyZ, true, true), Some(Shortcut::Redo));
        assert_eq!(shortcut(KeyCode::KeyY, true, false), Some(Shortcut::Redo));
        assert_eq!(shortcut(KeyCode::KeyS, true, false), Some(Shortcut::Save));
        assert_eq!(shortcut(KeyCode::KeyZ, false, false), None);
        assert_eq!(shortcut(KeyCode::KeyS, false, false), None);
    }

    #[test]
    fn keys_edit_only_in_edit_mode_and_ctrl_z_takes_it_back() {
        let mut desk = Desk::new();
        let start = desk.height();
        assert_eq!(desk.send(KeyCode::ArrowUp, false), Pressed::Unused);
        assert_eq!(desk.send(KeyCode::KeyE, false), Pressed::Used);
        // Holding the key down does not leave edit mode again.
        assert_eq!(desk.send(KeyCode::KeyE, true), Pressed::Unused);
        assert!(desk.editor.active());
        desk.editor.select(Some(ROBOT));
        // An arrow goes on while it is held.
        assert_eq!(desk.send(KeyCode::ArrowUp, true), Pressed::Used);
        assert!(desk.height() > start);
        desk.input.set(KeyCode::ControlLeft, true);
        assert_eq!(desk.send(KeyCode::KeyZ, false), Pressed::Used);
        assert_eq!(desk.height(), start);
        assert_eq!(desk.input.ctrl_alone_for(), None);
        // The program's keys are left to it.
        for key in [KeyCode::Tab, KeyCode::KeyT, KeyCode::Equal] {
            assert_eq!(desk.send(key, false), Pressed::Unused);
        }
    }

    #[test]
    fn enter_begins_c_centres_and_r_restarts() {
        let mut desk = Desk::new();
        desk.send(KeyCode::KeyE, false);
        assert_eq!(desk.send(KeyCode::Enter, false), Pressed::Used);
        assert_eq!((desk.scene.begun, desk.editor.active()), (1, false));
        let robot = desk.scene.object(ROBOT).expect("the robot stays").pose;
        assert_eq!(
            desk.send(KeyCode::KeyC, false),
            Pressed::Centre(robot.position)
        );
        assert_eq!(desk.send(KeyCode::KeyR, false), Pressed::Restarted);
        assert_eq!(desk.send(KeyCode::KeyR, true), Pressed::Unused);
    }

    #[test]
    fn ctrl_d_c_and_v_work_in_edit_mode_and_move_no_camera() {
        let mut desk = Desk::new();
        desk.input.set(KeyCode::ControlLeft, true);
        assert_eq!(desk.send(KeyCode::KeyV, false), Pressed::Unused);
        assert!(matches!(
            desk.send(KeyCode::KeyC, false),
            Pressed::Centre(_)
        ));
        desk.input.set(KeyCode::ControlLeft, false);
        desk.send(KeyCode::KeyE, false);
        desk.editor.select(Some(ROBOT));
        desk.input.set(KeyCode::ControlLeft, true);
        let held = |desk: &Desk, key| {
            let press = KeyPress {
                key,
                pressed: true,
                repeat: false,
            };
            holds(&desk.editor, press, &desk.input)
        };
        assert!(!held(&desk, KeyCode::KeyD) && !held(&desk, KeyCode::KeyS));
        assert!(held(&desk, KeyCode::KeyW));
        let count = desk.scene.layout.len();
        assert_eq!(desk.send(KeyCode::KeyD, false), Pressed::Used);
        assert_eq!(desk.send(KeyCode::KeyD, true), Pressed::Used);
        assert_eq!(desk.scene.layout.len(), count + 1);
        assert_eq!(desk.send(KeyCode::KeyC, false), Pressed::Used);
        assert_eq!(desk.send(KeyCode::KeyV, false), Pressed::Used);
        assert_eq!(desk.scene.layout.len(), count + 2);
        assert_eq!(desk.input.ctrl_alone_for(), None);
    }

    #[test]
    fn the_help_has_the_keys_of_the_program() {
        let help = help(&CATALOG);
        assert!(help.contains("default scene, L let another lead; in edit mode"));
        assert!(help.contains("the selected robot or block"), "{help}");
    }
}
