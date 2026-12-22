//! The object list: a search field, then cars, obstacles and the sun.

use egui::{
    Align2, CornerRadius, Margin, Response, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    TextStyle, Ui, WidgetInfo, pos2, vec2,
};

use super::icons::{self, Icon};
use super::theme::{self, ROW_HEIGHT};
use super::widgets::IconButton;
use crate::car::{CarSim, MAX_CARS, MAX_OBSTACLES};
use crate::editor::{Editor, Object};

/// The groups of objects in the list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Group {
    Cars,
    Obstacles,
}

/// `fill`: the list takes all the room there is, as in a docked panel.
pub(super) fn show(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, fill: bool) {
    let search_id = egui::Id::unique("outliner search");
    // Taken out of the memory while it is edited, and put back, to copy nothing.
    let mut search =
        ui.data_mut(|data| std::mem::take(data.get_temp_mut_or_default::<String>(search_id)));
    egui::Frame::NONE
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            let field = TextEdit::singleline(&mut search)
                .hint_text("Search objects")
                .desired_width(f32::INFINITY);
            ui.add(field);
        });
    ScrollArea::vertical()
        .auto_shrink([false, !fill])
        .show(ui, |ui| list(ui, editor, sim, search.trim()));
    ui.data_mut(|data| data.insert_temp(search_id, search));
}

fn list(ui: &mut Ui, editor: &mut Editor, sim: &mut CarSim, query: &str) {
    ui.spacing_mut().item_spacing.y = 1.0;
    let cars = sim.car_count();
    let obstacles = sim.layout().obstacles.len();
    let mut delete = false;
    for (group, title) in [
        (Group::Cars, format!("CARS  {cars} / {MAX_CARS}")),
        (
            Group::Obstacles,
            format!("OBSTACLES  {obstacles} / {MAX_OBSTACLES}"),
        ),
    ] {
        heading(ui, &title);
        for object in Object::all(sim) {
            let (icon, of, driven) = match object {
                Object::Car(id) => (Icon::Car, Group::Cars, sim.layout().driven == id),
                Object::Obstacle(_) => (Icon::Cube, Group::Obstacles, false),
            };
            if of != group {
                continue;
            }
            let name = object.name(sim);
            if !matches(&name, query) {
                continue;
            }
            let selected = editor.highlight() == Some(object);
            let response = row(ui, icon, &name, selected, driven);
            if response.clicked() || response.secondary_clicked() {
                editor.select(Some(object));
            }
            response.context_menu(|ui| {
                let entry = IconButton::new(Icon::Trash, "Delete (Del)")
                    .align_left()
                    .min_width(150.0);
                let button = ui.add_enabled(editor.can_delete(sim), entry);
                let button = button.on_disabled_hover_text("The last car cannot be deleted.");
                if button.clicked() {
                    delete = true;
                }
            });
        }
    }
    if delete {
        editor.delete(sim);
    }
    heading(ui, "ENVIRONMENT");
    sun_row(ui, editor, query);
}

/// The sun is not an object of the editor: choosing it selects nothing, which shows the
/// sun in the inspector. The row is marked only if it was chosen itself.
fn sun_row(ui: &mut Ui, editor: &mut Editor, query: &str) {
    let id = egui::Id::unique("outliner sun chosen");
    let nothing = editor.highlight().is_none();
    let chosen = nothing && ui.data(|data| data.get_temp(id).unwrap_or(false));
    let mut now = chosen;
    if matches("sun", query) && row(ui, Icon::Sun, "Sun", chosen, false).clicked() {
        editor.select(None);
        now = true;
    } else if !nothing {
        now = false;
    }
    ui.data_mut(|data| data.insert_temp(id, now));
}

/// Whether `name` contains `query`, ignoring the case of ASCII letters.
fn matches(name: &str, query: &str) -> bool {
    query.is_empty()
        || name
            .as_bytes()
            .windows(query.len())
            .any(|window| window.eq_ignore_ascii_case(query.as_bytes()))
}

fn heading(ui: &mut Ui, title: &str) {
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.bottom() - 4.0),
        Align2::LEFT_BOTTOM,
        title,
        TextStyle::Small.resolve(ui.style()),
        theme::of(ui.ctx()).dim,
    );
}

/// One line of the list.
fn row(ui: &mut Ui, icon: Icon, name: &str, selected: bool, driven: bool) -> Response {
    let theme = theme::of(ui.ctx());
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(egui::Role::Button, enabled, selected, name));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, CornerRadius::ZERO, theme.accent);
    } else if response.hovered() {
        painter.rect_filled(rect, CornerRadius::ZERO, theme.head);
    }
    let color = if selected {
        theme.on_accent
    } else {
        theme.text
    };
    let icon_rect = egui::Rect::from_min_size(
        pos2(rect.left() + 18.0, rect.center().y - icons::SIZE / 2.0),
        vec2(icons::SIZE, icons::SIZE),
    );
    icons::paint(painter, icon_rect, icon, color);
    let mut right = rect.right() - 8.0;
    if driven {
        let font = TextStyle::Small.resolve(ui.style());
        let tag = painter.layout_no_wrap("driven".to_owned(), font, color);
        let size = tag.size() + vec2(12.0, 2.0);
        let frame =
            egui::Rect::from_min_size(pos2(right - size.x, rect.center().y - size.y / 2.0), size);
        painter.rect_stroke(
            frame,
            CornerRadius::same(8),
            Stroke::new(1.0, color.gamma_multiply(0.7)),
            StrokeKind::Inside,
        );
        painter.galley(frame.min + vec2(6.0, 1.0), tag, color);
        right = frame.left() - 4.0;
    }
    // A long name is cut off rather than running under the tag.
    let mut clip = rect;
    clip.max.x = right;
    painter
        .with_clip_rect(clip.intersect(painter.clip_rect()))
        .text(
            pos2(icon_rect.right() + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            name,
            TextStyle::Body.resolve(ui.style()),
            color,
        );
    response
}
