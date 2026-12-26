//! A game of the program is played on the level that is in the editor, and the level comes back
//! as it was (`game::host`). The editor itself, its history and its file panel stay where they
//! are; what a game can change of the scene is kept beside it.

use super::SceneApp;
use crate::editor::Leaving;
use crate::level::Passive;
use crate::scene::Layout;
use crate::sun::Sun;
use crate::view_camera::ViewCamera;

/// The level in the editor and the view of it.
pub(super) struct Desk {
    layout: Layout,
    passive: Passive,
    sun: Sun,
    level_loaded: bool,
    camera: ViewCamera,
}

/// What tells whether the editor has changed the level.
#[derive(PartialEq)]
pub(crate) struct LevelMark {
    edits: u64,
    /// The zones are not counted by `edits`.
    passive: Passive,
}

impl SceneApp {
    /// From now on edit mode is not left but asked to be (`take_leaving`); the key `back`
    /// comes back to it.
    pub(crate) fn ask_before_playing(&mut self, back: &'static str) {
        self.editor.asks = true;
        self.editor.back = back;
    }

    /// The key that comes back to the editor, for its hints.
    pub(crate) fn set_way_back(&mut self, key: &'static str) {
        self.editor.back = key;
    }

    /// As the Play button.
    pub(crate) fn ask_to_play(&mut self) {
        self.editor.start(&mut self.scene);
    }

    pub(crate) fn take_leaving(&mut self) -> Option<Leaving> {
        self.editor.take_leaving()
    }

    /// Leaves edit mode as it was asked for: the level runs without a game.
    pub(crate) fn leave_editing(&mut self, how: Leaving) {
        let asks = std::mem::replace(&mut self.editor.asks, false);
        match how {
            Leaving::Resume => self.editor.toggle(),
            Leaving::Start => self.editor.start(&mut self.scene),
        }
        self.editor.asks = asks;
    }

    /// Leaves edit mode for a game: the level stands at its beginning, as if it had been
    /// loaded, until `end_play`.
    pub(crate) fn begin_play(&mut self) {
        self.editor.set_active(false);
        self.panels.play_begins();
        self.desk = Some(Box::new(Desk {
            layout: self.scene.layout().clone(),
            passive: self.scene.world().passive.clone(),
            sun: self.sun,
            level_loaded: self.level_loaded,
            camera: std::mem::take(&mut self.camera),
        }));
        self.level_loaded = true;
        self.restart();
    }

    /// The game is over: the editor is as it was, with its level, whatever the game did to it.
    pub(crate) fn end_play(&mut self) {
        let Some(desk) = self.desk.take() else {
            return;
        };
        let Desk {
            layout,
            passive,
            sun,
            level_loaded,
            camera,
        } = *desk;
        self.scene.put_back(layout, passive);
        self.sun = sun;
        self.level_loaded = level_loaded;
        self.camera = camera;
        self.editor.set_active(true);
    }

    pub(crate) fn level_mark(&self) -> LevelMark {
        LevelMark {
            edits: self.scene.edits(),
            passive: self.scene.world().passive.clone(),
        }
    }

    /// Says in the editor what the program did, and in the log.
    pub(crate) fn tell(&mut self, text: String) {
        self.files.tell(text);
    }

    /// `tell` for what has failed.
    pub(crate) fn fail(&mut self, text: String) {
        self.files.fail(text);
    }

    /// Shows a line of the log in the editor.
    pub(crate) fn show_message(&mut self, text: String, error: bool) {
        self.files.show(text, error);
    }
}
