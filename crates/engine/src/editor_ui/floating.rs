//! The floating layout: the 3D view fills the window, with translucent cards over it (the
//! scene file, the object list, the inspector, the console or the asset browser when one
//! is open and, if something failed, the errors) and a bar of tools at the bottom. The cards
//! stay clear of each other and of the bar.

use egui::{
    Align2, Area, Context, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, ScrollArea, Sense,
    Stroke, TextStyle, Ui, WidgetInfo, pos2, vec2,
};

use super::browser::Browser;
use super::icons::{self, Icon};
use super::theme::{self, ROW_HEIGHT};
use super::widgets::IconButton;
use super::{Actions, EditorUi, Model, Tab, inspector, outliner, settings, status, toolbar};
use crate::editor::{EditScene, Spawn};
use crate::ui_layer;

/// Distance of the cards from the edges of the window, in points.
const MARGIN: f32 = 12.0;
/// Distance between cards.
const GAP: f32 = 8.0;
/// Width of the scene file card and the object list.
const LEFT_WIDTH: f32 = 220.0;
const INSPECTOR_WIDTH: f32 = 310.0;
/// The widest the errors card gets.
const ERRORS_WIDTH: f32 = 420.0;
/// Height of the card of the console and the asset browser, if the window has the room.
const BOTTOM_HEIGHT: f32 = 200.0;
/// Room kept free at the bottom for the bar.
const BAR_ROOM: f32 = MARGIN + 40.0 + GAP;
/// Corner radius of the cards.
const CARD_RADIUS: u8 = 10;

/// The cards, by the names their places are remembered under.
pub(super) const FILE: &str = "file";
pub(super) const OUTLINER: &str = "outliner";
pub(super) const INSPECTOR: &str = "inspector";
pub(super) const ERRORS: &str = "errors";
pub(super) const BAR: &str = "bar";
pub(super) const BOTTOM: &str = "bottom";

/// The id of the card `name`.
pub(super) fn card_id(name: &'static str) -> Id {
    Id::unique(("editor card", name))
}

pub(super) fn show<S: EditScene>(
    context: &Context,
    panels: &mut EditorUi,
    model: Model<'_, S>,
    spawn: Spawn,
    actions: &mut Actions,
) {
    let Model {
        editor,
        scene,
        sun,
        files,
        data,
    } = model;
    let screen = context.content_rect();
    let top = screen.top() + MARGIN;
    let left = screen.left() + MARGIN;
    let right = screen.right() - MARGIN - INSPECTOR_WIDTH;
    let bottom = screen.bottom() - BAR_ROOM;

    let file = card(context, FILE, pos2(left, top), LEFT_WIDTH, |ui| {
        Frame::NONE.inner_margin(Margin::same(6)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                toolbar::file_controls(ui, editor, scene, sun, files, true);
            });
        });
    });
    let between = Rect::from_min_max(
        pos2(left + LEFT_WIDTH, screen.top()),
        pos2(right, screen.bottom()),
    );
    ui_layer::set_free_area(context, between);
    let below = file.bottom() + GAP;
    card(context, OUTLINER, pos2(left, below), LEFT_WIDTH, |ui| {
        ui.set_max_height(bottom - below - 2.0);
        titled(ui, OUTLINER, "Outliner", |ui| {
            outliner::show(ui, editor, scene, false, spawn.at);
        });
    });
    card(
        context,
        INSPECTOR,
        pos2(right, top),
        INSPECTOR_WIDTH,
        |ui| {
            ui.set_max_height(bottom - top - 2.0);
            titled(ui, INSPECTOR, "Inspector", |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        inspector::show(ui, editor, scene, sun, data, actions);
                    });
            });
        },
    );
    // The console or the browser lies between the side cards, above the bar.
    let from = left + LEFT_WIDTH + GAP;
    let mut free = bottom;
    if panels.bottom.is_some() {
        let height = BOTTOM_HEIGHT.min((bottom - top) / 2.0);
        let width = right - GAP - from;
        card(context, BOTTOM, pos2(from, bottom - height), width, |ui| {
            ui.set_height(height - 2.0);
            Frame::NONE.inner_margin(Margin::same(8)).show(ui, |ui| {
                panels.bottom_panel(ui, editor, scene, sun, files);
            });
        });
        free = bottom - height - GAP;
    }
    if status::has_errors(files, data) {
        let width = (right - GAP - from).min(ERRORS_WIDTH);
        card(context, ERRORS, pos2(from, top), width, |ui| {
            ui.set_max_height(free - top - 2.0);
            Frame::NONE.inner_margin(Margin::same(10)).show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, true])
                    .show(ui, |ui| status::errors(ui, files, data));
            });
        });
    }
    Area::new(card_id(BAR))
        .order(Order::Middle)
        .movable(false)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -MARGIN))
        .show(context, |ui| {
            card_frame(ui).inner_margin(Margin::same(6)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    toolbar::history(ui, editor, scene, sun);
                    ui.separator();
                    toolbar::tools(ui, editor, &mut panels.settings.snap);
                    ui.separator();
                    toolbar::add_menu(ui, editor, scene, spawn);
                    toolbar::program_menus(ui, &mut panels.menus);
                    ui.separator();
                    toolbar::play(ui, editor, scene);
                    ui.separator();
                    let open = panels.bottom == Some(Tab::Console);
                    if panels.console.button(ui, panels.log, open) {
                        Tab::toggle(&mut panels.bottom, Tab::Console);
                    }
                    if Browser::button(ui, panels.bottom == Some(Tab::Assets)) {
                        Tab::toggle(&mut panels.bottom, Tab::Assets);
                    }
                    ui.separator();
                    let gear = ui.add(IconButton::new(Icon::Gear, "Settings"));
                    settings::menu(&gear, &mut panels.settings);
                    let hide = ui.add(IconButton::new(Icon::Hide, "Hide UI"));
                    if hide.on_hover_text("H").clicked() {
                        panels.hidden = true;
                    }
                });
            });
        });
}

/// The translucent box of a card.
fn card_frame(ui: &Ui) -> Frame {
    let theme = theme::of(ui.ctx());
    Frame::NONE
        .fill(theme.float)
        .stroke(Stroke::new(1.0, theme.line))
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .shadow(ui.visuals().window_shadow)
}

/// A card of `width` at `at`. Returns where it is.
fn card(
    context: &Context,
    name: &'static str,
    at: Pos2,
    width: f32,
    add: impl FnOnce(&mut Ui),
) -> Rect {
    Area::new(card_id(name))
        .order(Order::Middle)
        .movable(false)
        .fixed_pos(at)
        .show(context, |ui| {
            card_frame(ui).show(ui, |ui| {
                // The border takes a point on each side.
                ui.set_width(width - 2.0);
                add(ui);
            });
        })
        .response
        .rect
}

/// The title of a card, which folds it up, and below it the body.
fn titled(ui: &mut Ui, name: &'static str, title: &'static str, body: impl FnOnce(&mut Ui)) {
    let theme = theme::of(ui.ctx());
    let spacing = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.y = 0.0;
    let id = Id::unique(("editor card open", name));
    let mut open = ui.data(|data| data.get_temp(id).unwrap_or(true));
    let size = vec2(ui.available_width(), ROW_HEIGHT + 4.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(egui::Role::DisclosureTriangle, enabled, title));
    if response.clicked() {
        open = !open;
        ui.data_mut(|data| data.insert_temp(id, open));
    }
    let radius = CARD_RADIUS - 1;
    let below = if open { 0 } else { radius };
    let corners = CornerRadius {
        nw: radius,
        ne: radius,
        sw: below,
        se: below,
    };
    let painter = ui.painter();
    painter.rect_filled(rect, corners, theme.head);
    let chevron = Rect::from_center_size(
        pos2(rect.left() + 14.0, rect.center().y),
        vec2(icons::SIZE, icons::SIZE),
    );
    let icon = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    icons::paint(painter, chevron, icon, theme.dim);
    painter.text(
        pos2(rect.left() + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        TextStyle::Body.resolve(ui.style()),
        theme.text,
    );
    if open {
        ui.spacing_mut().item_spacing = spacing;
        body(ui);
    }
}
