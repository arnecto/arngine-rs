//! What a game shows over the picture: panels with lines of text, bars and buttons. It is
//! drawn with egui, of which a game sees nothing; `raw_ui` lends it to a program in Rust that
//! needs more.

use egui::{
    Align2, Area, Button, Color32, CornerRadius, Frame, Id, LayerId, Margin, Order, RichText,
    Sense, Stroke, TextWrapMode, vec2,
};

use super::context::{queries, saved_queries};
use super::event::TimerId;
use super::module::Context;
use super::save::SaveValue;
use super::state::State;
use crate::base::Pose;
use crate::log;
use crate::scene::SceneApp;
use crate::world::ObjectId;

/// From the edge of the window, and between two panels of one place, in points.
const MARGIN: f32 = 12.0;
const GAP: f32 = 6.0;
const TEXT_SIZE: f32 = 18.0;
const TITLE_SIZE: f32 = 30.0;
const BAR_SIZE: egui::Vec2 = vec2(180.0, 10.0);
const RADIUS: u8 = 6;
/// The lines of the crosshair begin and end so far from the middle.
const CROSS_GAP: f32 = 4.0;
const CROSS_REACH: f32 = 11.0;

const TEXT: Color32 = Color32::from_rgb(0xf0, 0xf1, 0xf3);
/// Premultiplied alpha.
const PANEL: Color32 = Color32::from_rgba_premultiplied(14, 15, 17, 190);
const RAIL: Color32 = Color32::from_rgb(0x3a, 0x3e, 0x44);
const ACCENT: Color32 = Color32::from_rgb(0x3d, 0x8b, 0xfd);
/// A button under the pointer and one that is held.
const ACCENT_HOVERED: Color32 = Color32::from_rgb(0x5f, 0xa1, 0xff);
const ACCENT_HELD: Color32 = Color32::from_rgb(0x2b, 0x6f, 0xd6);

/// Where a panel is in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    TopLeft,
    Top,
    TopRight,
    Left,
    Centre,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

const PLACES: usize = 9;

impl Place {
    fn anchor(self) -> Align2 {
        match self {
            Self::TopLeft => Align2::LEFT_TOP,
            Self::Top => Align2::CENTER_TOP,
            Self::TopRight => Align2::RIGHT_TOP,
            Self::Left => Align2::LEFT_CENTER,
            Self::Centre => Align2::CENTER_CENTER,
            Self::Right => Align2::RIGHT_CENTER,
            Self::BottomLeft => Align2::LEFT_BOTTOM,
            Self::Bottom => Align2::CENTER_BOTTOM,
            Self::BottomRight => Align2::RIGHT_BOTTOM,
        }
    }
}

/// What a game can ask and draw in a frame. A module may add questions to it.
pub struct Ui<'a> {
    app: &'a SceneApp,
    state: &'a State,
    root: &'a mut egui::Ui,
    /// The actions whose buttons were clicked, as in `Held`.
    clicked: &'a mut u32,
    /// The height that the panels of each place take up so far, and how many there are.
    taken: [(f32, u32); PLACES],
}

queries!(Ui);
saved_queries!(Ui);

impl Context for Ui<'_> {
    fn app(&self) -> &SceneApp {
        self.app
    }
}

impl<'a> Ui<'a> {
    pub(super) fn new(
        app: &'a SceneApp,
        state: &'a State,
        root: &'a mut egui::Ui,
        clicked: &'a mut u32,
    ) -> Self {
        Self {
            app,
            state,
            root,
            clicked,
            taken: [(0.0, 0); PLACES],
        }
    }
}

/// What the engine's pause menu was told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Resume,
    Restart,
    Quit,
}

impl Ui<'_> {
    /// Leaves `height` points free in the middle of the top, for what is not the game's.
    #[cfg(feature = "editor")]
    pub(super) fn leave_top(&mut self, height: f32) {
        self.taken[Place::Top as usize].0 = height;
    }

    /// Whether the game is paused.
    pub fn paused(&self) -> bool {
        self.state.paused
    }

    pub(super) fn wants_crosshair(&self) -> bool {
        self.state.crosshair && !self.state.paused
    }

    /// A small cross in the middle, of light lines with dark edges, so that it is seen before
    /// anything (`Tick::show_crosshair`).
    pub(super) fn crosshair(&mut self) {
        let context = self.root.ctx();
        let layer = LayerId::new(Order::Background, Id::unique("game crosshair"));
        let painter = context.layer_painter(layer);
        let centre = context.content_rect().center();
        for (width, colour) in [(4.0, PANEL), (2.0, TEXT)] {
            for way in [vec2(1.0, 0.0), vec2(0.0, 1.0)] {
                for side in [-way, way] {
                    let line = [centre + side * CROSS_GAP, centre + side * CROSS_REACH];
                    painter.line_segment(line, Stroke::new(width, colour));
                }
            }
        }
    }

    /// The pause menu of a game that draws none.
    pub(super) fn default_menu(&mut self) -> Option<Choice> {
        let mut choice = None;
        self.panel(Place::Centre, |panel| {
            panel.title("Paused");
            for (text, told) in [
                ("Resume", Choice::Resume),
                ("Restart", Choice::Restart),
                ("Quit", Choice::Quit),
            ] {
                if panel.clickable(text) {
                    choice = Some(told);
                }
            }
        });
        choice
    }

    /// Draws a panel as large as what `content` puts into it, one below the other. A second
    /// panel at the same place goes below the first, or above it at the bottom.
    pub fn panel(&mut self, place: Place, content: impl FnOnce(&mut Panel)) {
        let (height, count) = &mut self.taken[place as usize];
        let anchor = place.anchor();
        let side = |align: egui::Align| -align.to_sign() * MARGIN;
        let along = if anchor.y() == egui::Align::Max {
            -*height
        } else {
            *height
        };
        let offset = vec2(side(anchor.x()), side(anchor.y()) + along);
        let (actions, clicked) = (&self.state.actions, &mut *self.clicked);
        let shown = Area::new(Id::unique(("game panel", place as usize, *count)))
            .order(Order::Middle)
            .anchor(anchor, offset)
            .fade_in(false)
            .show(self.root.ctx(), |ui| {
                let frame = Frame::NONE
                    .fill(PANEL)
                    .corner_radius(CornerRadius::same(RADIUS))
                    .inner_margin(Margin::symmetric(12, 8));
                frame.show(ui, |ui| {
                    // A button keeps its size under the pointer, or it would move away.
                    let widgets = &mut ui.visuals_mut().widgets;
                    for (state, fill) in [
                        (&mut widgets.inactive, ACCENT),
                        (&mut widgets.hovered, ACCENT_HOVERED),
                        (&mut widgets.active, ACCENT_HELD),
                    ] {
                        state.weak_bg_fill = fill;
                        state.bg_stroke = Stroke::NONE;
                        state.expansion = 0.0;
                    }
                    content(&mut Panel {
                        ui,
                        actions,
                        clicked,
                    });
                });
            });
        *height += shown.response.rect.height() + GAP;
        *count += 1;
    }
}

/// The content of a panel, see `Ui::panel`.
pub struct Panel<'a> {
    ui: &'a mut egui::Ui,
    actions: &'a super::actions::Actions,
    clicked: &'a mut u32,
}

impl Panel<'_> {
    /// A line of text.
    pub fn text(&mut self, text: &str) {
        self.line(text, TEXT_SIZE);
    }

    /// A line of large text.
    pub fn title(&mut self, text: &str) {
        self.line(text, TITLE_SIZE);
    }

    fn line(&mut self, text: &str, size: f32) {
        let text = RichText::new(text).size(size).color(TEXT);
        // The text is not to be marked with the pointer.
        self.ui
            .add(egui::Label::new(text).selectable(false).extend());
    }

    /// A bar that is filled from 0, empty, to 1, full.
    pub fn bar(&mut self, filled: f32) {
        // What is no number is empty.
        let filled = if filled.is_nan() {
            0.0
        } else {
            filled.clamp(0.0, 1.0)
        };
        let (rect, _) = self.ui.allocate_exact_size(BAR_SIZE, Sense::hover());
        let radius = BAR_SIZE.y / 2.0;
        let painter = self.ui.painter();
        painter.rect_filled(rect, radius, RAIL);
        if filled > 0.0 {
            let width = (BAR_SIZE.x * filled).max(BAR_SIZE.y);
            let part = egui::Rect::from_min_size(rect.min, vec2(width, BAR_SIZE.y));
            painter.rect_filled(part, radius, ACCENT);
        }
    }

    /// A button that is the same as a key of `action`: a click on it is `Tick::pressed` of
    /// the first player in the next step. Only the pointer reaches it, so that no key of the
    /// game clicks it.
    pub fn button(&mut self, action: &str, text: &str) {
        if self.clickable(text) {
            let bit = self.actions.bit(action);
            if bit == 0 {
                log::error(
                    "game",
                    format_args!("a button asks for the action \"{action}\", which there is not"),
                );
            }
            *self.clicked |= bit;
        }
    }

    /// Draws a button; whether it was clicked.
    fn clickable(&mut self, text: &str) -> bool {
        let button = Button::new(RichText::new(text).size(TEXT_SIZE).color(TEXT))
            .wrap_mode(TextWrapMode::Extend)
            .corner_radius(CornerRadius::same(RADIUS))
            .sense(Sense::CLICK);
        self.ui.add(button).clicked()
    }
}

/// egui itself, for what panels cannot do. Not for games that a script could be: what is
/// drawn with it is not part of the game API.
pub fn raw_ui<'a>(ui: &'a mut Ui<'_>) -> &'a mut egui::Ui {
    ui.root
}
