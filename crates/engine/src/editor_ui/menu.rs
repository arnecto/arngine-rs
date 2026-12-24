//! The menu of the selection: Duplicate, Copy, Paste, Delete and, for what has a parent,
//! Unparent, in the object list and, after a right click, in the 3D view.

use egui::{Area, Frame, Id, Order, Pos2, Ui, pos2};
use glam::Vec3;

use super::icons::Icon;
use super::widgets::IconButton;
use crate::editor::{EditScene, Editor};

/// Width of the entries, in points.
const WIDTH: f32 = 170.0;

/// An entry that was chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Duplicate,
    Copy,
    Paste,
    Delete,
    Unparent,
}

impl Action {
    /// `look` is where Paste puts what was copied.
    pub(super) fn run<S: EditScene>(self, editor: &mut Editor<S>, scene: &mut S, look: Vec3) {
        match self {
            Self::Duplicate => editor.duplicate(scene),
            Self::Copy => editor.copy(scene),
            Self::Paste => editor.paste(scene, look),
            Self::Delete => editor.delete(scene),
            Self::Unparent => editor.unparent(scene),
        }
    }
}

/// The entries; returns the one that was clicked.
pub(super) fn entries<S: EditScene>(ui: &mut Ui, editor: &Editor<S>, scene: &S) -> Option<Action> {
    let some = !editor.selection().is_empty();
    let why = editor.delete_refusal(scene).unwrap_or_default();
    let all = [
        (Action::Duplicate, Icon::Blank, "Duplicate (Ctrl+D)", some),
        (Action::Copy, Icon::Blank, "Copy (Ctrl+C)", some),
        (
            Action::Paste,
            Icon::Blank,
            "Paste (Ctrl+V)",
            editor.can_paste(),
        ),
        (
            Action::Delete,
            Icon::Trash,
            "Delete (Del)",
            editor.can_delete(scene),
        ),
    ];
    let mut chosen = None;
    for (action, icon, label, enabled) in all {
        let entry = IconButton::new(icon, label).align_left().min_width(WIDTH);
        let button = ui.add_enabled(enabled, entry);
        let button = match action {
            Action::Delete => button.on_disabled_hover_text(why),
            _ => button,
        };
        if button.clicked() {
            chosen = Some(action);
        }
    }
    if editor.can_unparent(scene) {
        let entry = IconButton::new(Icon::Blank, "Unparent")
            .align_left()
            .min_width(WIDTH);
        if ui.add(entry).clicked() {
            chosen = Some(Action::Unparent);
        }
    }
    chosen
}

/// The menu opened by a right click in the view.
#[derive(Debug)]
pub(super) struct ViewMenu {
    /// In window pixels.
    pixel: (f64, f64),
    /// Not drawn yet: the frame that sees the click itself does not close it.
    fresh: bool,
}

impl ViewMenu {
    pub(super) fn at(pixel: (f64, f64)) -> Self {
        Self { pixel, fresh: true }
    }

    /// Draws it and carries out what is chosen; `false` once it is to close.
    pub(super) fn show<S: EditScene>(
        &mut self,
        root: &Ui,
        editor: &mut Editor<S>,
        scene: &mut S,
        look: Vec3,
    ) -> bool {
        let context = root.ctx();
        let scale = context.pixels_per_point();
        let at: Pos2 = pos2(self.pixel.0 as f32 / scale, self.pixel.1 as f32 / scale);
        let area = Area::new(Id::unique("editor view menu"))
            .order(Order::Foreground)
            .fixed_pos(at)
            .constrain(true)
            .show(context, |ui| {
                Frame::menu(ui.style())
                    .show(ui, |ui| entries(ui, editor, scene))
                    .inner
            });
        if let Some(action) = area.inner {
            action.run(editor, scene, look);
            return false;
        }
        // A press beside it, on a panel or in the view.
        let beside = !std::mem::take(&mut self.fresh)
            && context.input(|input| {
                let pointer = input.pointer.interact_pos();
                input.pointer.any_pressed()
                    && pointer.is_some_and(|at| !area.response.rect.contains(at))
            });
        !beside
    }
}
