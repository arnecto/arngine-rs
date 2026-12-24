//! The object list: a search field, then the groups of objects, the zones and the sun.

use egui::{
    Align2, CornerRadius, Margin, Response, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    TextStyle, Ui, WidgetInfo, pos2, vec2,
};

use super::icons::{self, Icon};
use super::theme::{self, ROW_HEIGHT};
use super::widgets::IconButton;
use crate::editor::{self, EditScene, Editor, ObjectView};
use crate::object::{Group, PropertyKind, Value};
use crate::world::ObjectId;
use crate::zone;

/// `fill`: the list takes all the room there is, as in a docked panel.
pub(super) fn show<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, scene: &mut S, fill: bool) {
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
        .show(ui, |ui| list(ui, editor, scene, search.trim()));
    ui.data_mut(|data| data.insert_temp(search_id, search));
}

/// What was asked for in the list; carried out when the list is drawn.
#[derive(Default)]
struct Asked {
    select: Option<(ObjectId, Pick)>,
    delete: bool,
}

/// How a row was clicked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Only,
    /// Ctrl: added or taken out.
    Toggle,
    /// Shift: everything from the last click to here.
    Range,
}

fn list<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, scene: &mut S, query: &str) {
    ui.spacing_mut().item_spacing.y = 1.0;
    let mut asked = Asked::default();
    for group in scene.catalog().groups {
        let objects = scene.objects();
        list_group(ui, editor, scene, group, objects, query, &mut asked);
    }
    // They cannot be added here yet, so the heading is only shown when there are some.
    if !scene.world().passive.zones.is_empty() {
        let zones = editor::zones(scene);
        list_group(ui, editor, scene, &zone::GROUP, zones, query, &mut asked);
    }
    match asked.select {
        Some((id, Pick::Only)) => editor.select(Some(id)),
        Some((id, Pick::Toggle)) => editor.toggle_selected(id),
        Some((id, Pick::Range)) => editor.select_range(&listed(scene, query), id),
        None => {}
    }
    if asked.delete {
        editor.delete(scene);
    }
    heading(ui, "ENVIRONMENT");
    sun_row(ui, editor, query);
}

/// The objects and zones that the list shows, in its order.
fn listed<S: EditScene>(scene: &S, query: &str) -> Vec<ObjectId> {
    let mut all = Vec::new();
    for group in scene.catalog().groups {
        let of_group = scene
            .objects()
            .filter(|object| std::ptr::eq(object.group, group));
        let shown = of_group.filter(|object| matches(&object.name.to_string(), query));
        all.extend(shown.map(|object| object.id));
    }
    let zones = editor::zones(scene);
    let shown = zones.filter(|object| matches(&object.name.to_string(), query));
    all.extend(shown.map(|object| object.id));
    all
}

/// A heading with the count, and those of `objects` that are of `group` and fit `query`.
fn list_group<'a, S: EditScene>(
    ui: &mut Ui,
    editor: &Editor<S>,
    scene: &S,
    group: &'static Group,
    objects: impl Iterator<Item = ObjectView<'a>>,
    query: &str,
    asked: &mut Asked,
) {
    let count = editor::count(scene, group);
    heading(ui, &format!("{}  {count} / {}", group.title, group.most));
    for object in objects.filter(|object| std::ptr::eq(object.group, group)) {
        let name = object.name.to_string();
        if !matches(&name, query) {
            continue;
        }
        // The selection as this frame's clicks leave it.
        let selected = match asked.select {
            Some((chosen, Pick::Only)) => chosen == object.id,
            _ => editor.is_selected(object.id),
        };
        let response = row(
            ui,
            Icon::Marks(group.icon),
            &name,
            selected,
            tag(scene, &object),
        );
        if response.clicked() {
            let modifiers = ui.input(|input| input.modifiers);
            let pick = if modifiers.shift {
                Pick::Range
            } else if modifiers.command {
                Pick::Toggle
            } else {
                Pick::Only
            };
            asked.select = Some((object.id, pick));
        }
        // The menu of a selected row is for all that is selected.
        if response.secondary_clicked() && !editor.is_selected(object.id) {
            asked.select = Some((object.id, Pick::Only));
        }
        response.context_menu(|ui| {
            let entry = IconButton::new(Icon::Trash, "Delete (Del)")
                .align_left()
                .min_width(150.0);
            let button = ui.add_enabled(editor.can_delete(scene), entry);
            let why = editor.delete_refusal(scene).unwrap_or(group.needed);
            let button = button.on_disabled_hover_text(why);
            if button.clicked() {
                asked.delete = true;
            }
        });
    }
}

/// What marks an object that has something only one can have.
fn tag<S: EditScene>(scene: &S, object: &ObjectView) -> Option<&'static str> {
    let mut properties = object.sections.iter().flat_map(|s| s.properties);
    properties.find_map(|property| match property.kind {
        PropertyKind::OnlyOne { tag, .. } => {
            (scene.value(object.id, property.name) == Some(Value::Flag(true))).then_some(tag)
        }
        _ => None,
    })
}

/// The sun is not an object of the editor: choosing it selects nothing, which shows the
/// sun in the inspector. The row is marked only if it was chosen itself.
fn sun_row<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, query: &str) {
    let id = egui::Id::unique("outliner sun chosen");
    let nothing = editor.selected().is_none();
    let chosen = nothing && ui.data(|data| data.get_temp(id).unwrap_or(false));
    let mut now = chosen;
    if matches("sun", query) && row(ui, Icon::Sun, "Sun", chosen, None).clicked() {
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

/// One line of the list, with `tag` in a frame at its end.
fn row(ui: &mut Ui, icon: Icon, name: &str, selected: bool, tag: Option<&'static str>) -> Response {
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
    if let Some(tag) = tag {
        let font = TextStyle::Small.resolve(ui.style());
        let tag = painter.layout_no_wrap(tag.to_owned(), font, color);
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
