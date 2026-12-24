//! The object list: a search field, then the groups of objects, the zones and the environment. What
//! has a parent is listed under it, not in its own group, and moves with it. A row dragged
//! onto another puts it (or the selection it is part of) under that one; dragged onto a
//! heading or the empty space it is taken out again.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use egui::{
    Align2, CornerRadius, CursorIcon, DragAndDrop, Margin, Response, ScrollArea, Sense, Shape,
    Stroke, StrokeKind, TextEdit, TextStyle, Ui, WidgetInfo, pos2, vec2,
};
use glam::Vec3;

use super::icons::{self, Icon};
use super::menu;
use super::theme::{self, ROW_HEIGHT};
use crate::editor::{self, EditScene, Editor, Name};
use crate::object::{Group, PropertyKind, Section, Value};
use crate::world::ObjectId;
use crate::zone;

/// How far a child is set in from its parent.
const INDENT: f32 = 14.0;

/// The rows being dragged.
struct Dragged(Vec<ObjectId>);

/// A line of the list.
enum Line {
    Heading(&'static Group),
    Row(Entry),
}

/// An object or zone in the list.
struct Entry {
    id: ObjectId,
    name: String,
    group: &'static Group,
    sections: &'static [Section],
    depth: u16,
    /// Whether something is under it, and whether that is shown.
    open: Option<bool>,
}

/// The lines as last made, and what they were made from: they are only made anew when the
/// objects, their names or parents, the search or what is folded change.
#[derive(Clone, Default)]
struct Tree {
    key: Option<u64>,
    lines: Arc<Vec<Line>>,
    /// What is shown without what is under it.
    folded: Vec<ObjectId>,
}

/// `fill`: the list takes all the room there is, as in a docked panel.
/// `look`: where Paste of the row menu puts what was copied.
pub(super) fn show<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    fill: bool,
    look: Vec3,
) {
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
        .show(ui, |ui| list(ui, editor, scene, search.trim(), look, fill));
    ui.data_mut(|data| data.insert_temp(search_id, search));
}

/// What was asked for in the list; carried out when the list is drawn.
#[derive(Default)]
struct Asked {
    select: Option<(ObjectId, Pick)>,
    action: Option<menu::Action>,
    /// What to put under what, or under nothing.
    parent: Option<(Arc<Dragged>, Option<ObjectId>)>,
    /// A row whose children are to be shown or hidden.
    fold: Option<ObjectId>,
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

fn list<S: EditScene>(
    ui: &mut Ui,
    editor: &mut Editor<S>,
    scene: &mut S,
    query: &str,
    look: Vec3,
    fill: bool,
) {
    ui.spacing_mut().item_spacing.y = 1.0;
    let tree_id = egui::Id::unique("outliner tree");
    let mut tree =
        ui.data_mut(|data| std::mem::take(data.get_temp_mut_or_default::<Tree>(tree_id)));
    let key = key(scene, query, &tree.folded);
    if tree.key != Some(key) {
        tree.key = Some(key);
        tree.lines = Arc::new(lines(scene, query, &tree.folded));
    }
    let mut asked = Asked::default();
    for line in tree.lines.iter() {
        match line {
            Line::Heading(group) => {
                let count = editor::count(scene, group);
                let title = format!("{}  {count} / {}", group.title, group.most);
                let response = heading(ui, &title);
                drop_on(ui, &response, None, &mut asked);
            }
            Line::Row(entry) => object_row(ui, editor, scene, entry, &mut asked),
        }
    }
    match asked.select {
        Some((id, Pick::Only)) => editor.select(Some(id)),
        Some((id, Pick::Toggle)) => editor.toggle_selected(id),
        Some((id, Pick::Range)) => editor.select_range(&listed(&tree.lines), id),
        None => {}
    }
    if let Some(action) = asked.action {
        action.run(editor, scene, look);
    }
    heading(ui, "ENVIRONMENT");
    sun_row(ui, editor, query);
    // Only while something is dragged, so that the list is otherwise as long as its lines.
    if DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx()) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let height = if fill { ui.available_height() } else { 0.0 };
        let size = vec2(ui.available_width(), height.max(ROW_HEIGHT));
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().text(
            pos2(rect.center().x, rect.top() + ROW_HEIGHT / 2.0),
            Align2::CENTER_CENTER,
            "Drop here to unparent",
            TextStyle::Small.resolve(ui.style()),
            theme::of(ui.ctx()).dim,
        );
        drop_on(ui, &response, None, &mut asked);
    }
    if let Some(id) = asked.fold {
        match tree.folded.iter().position(|&folded| folded == id) {
            Some(at) => {
                tree.folded.remove(at);
            }
            None => tree.folded.push(id),
        }
    }
    if let Some((dragged, parent)) = asked.parent
        && editor.set_parent(scene, &dragged.0, parent)
    {
        // What it was dropped on shows it.
        tree.folded.retain(|&folded| Some(folded) != parent);
    }
    ui.data_mut(|data| data.insert_temp(tree_id, tree));
}

/// Marks `response` while rows are held over it, and takes them when they are let go.
fn drop_on(ui: &Ui, response: &Response, parent: Option<ObjectId>, asked: &mut Asked) {
    if response.dnd_hover_payload::<Dragged>().is_some() {
        ui.painter().rect_stroke(
            response.rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, theme::of(ui.ctx()).accent),
            StrokeKind::Inside,
        );
    }
    if let Some(dragged) = response.dnd_release_payload::<Dragged>() {
        asked.parent = Some((dragged, parent));
    }
}

fn object_row<S: EditScene>(
    ui: &mut Ui,
    editor: &Editor<S>,
    scene: &S,
    entry: &Entry,
    asked: &mut Asked,
) {
    let id = entry.id;
    // The selection as this frame's clicks leave it.
    let selected = match asked.select {
        Some((chosen, Pick::Only)) => chosen == id,
        _ => editor.is_selected(id),
    };
    let indent = INDENT * f32::from(entry.depth);
    let response = row(
        ui,
        Icon::Marks(entry.group.icon),
        &entry.name,
        selected,
        tag(scene, id, entry.sections),
        indent,
    );
    if response.drag_started_by(egui::PointerButton::Primary) {
        let dragged = if editor.is_selected(id) {
            editor.selection().to_vec()
        } else {
            vec![id]
        };
        response.dnd_set_drag_payload(Dragged(dragged));
    }
    drop_on(ui, &response, Some(id), asked);
    if let Some(open) = entry.open
        && fold_button(ui, &response, open, indent, selected)
    {
        asked.fold = Some(id);
    }
    if response.clicked() {
        let modifiers = ui.input(|input| input.modifiers);
        let pick = if modifiers.shift {
            Pick::Range
        } else if modifiers.command {
            Pick::Toggle
        } else {
            Pick::Only
        };
        asked.select = Some((id, pick));
    }
    // The menu of a selected row is for all that is selected.
    if response.secondary_clicked() && !editor.is_selected(id) {
        asked.select = Some((id, Pick::Only));
    }
    response.context_menu(|ui| {
        if let Some(action) = menu::entries(ui, editor, scene) {
            asked.action = Some(action);
        }
    });
}

/// The triangle before a row with children; `true` if it was clicked.
fn fold_button(ui: &Ui, row: &Response, open: bool, indent: f32, selected: bool) -> bool {
    let centre = pos2(row.rect.left() + indent + 10.0, row.rect.center().y);
    let rect = egui::Rect::from_center_size(centre, vec2(14.0, ROW_HEIGHT));
    let response = ui.interact(rect, row.id.with("fold"), Sense::click());
    let label = if open { "Collapse" } else { "Expand" };
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let theme = theme::of(ui.ctx());
    let color = if selected { theme.on_accent } else { theme.dim };
    let points = if open {
        [[-4.0, -2.0], [4.0, -2.0], [0.0, 3.0]]
    } else {
        [[-2.0, -4.0], [3.0, 0.0], [-2.0, 4.0]]
    };
    ui.painter().add(Shape::convex_polygon(
        points.map(|[x, y]| centre + vec2(x, y)).to_vec(),
        color,
        Stroke::NONE,
    ));
    response.clicked()
}

/// What the lines depend on. No allocation.
fn key<S: EditScene>(scene: &S, query: &str, folded: &[ObjectId]) -> u64 {
    let mut hasher = DefaultHasher::new();
    query.hash(&mut hasher);
    folded.hash(&mut hasher);
    let parents = &scene.world().passive.parents;
    for object in scene.objects().chain(editor::zones(scene)) {
        object.id.hash(&mut hasher);
        std::ptr::from_ref(object.group).hash(&mut hasher);
        match object.name {
            Name::Numbered(called, number) => (called, number).hash(&mut hasher),
            Name::Own(name) => name.hash(&mut hasher),
        }
        parents.get(object.id).hash(&mut hasher);
    }
    hasher.finish()
}

/// The headings and rows. A heading is followed by the objects of its group that have no
/// parent, each with all under it. A search shows what fits and what that is under, and
/// opens what is folded.
fn lines<S: EditScene>(scene: &S, query: &str, folded: &[ObjectId]) -> Vec<Line> {
    let objects: Vec<_> = scene.objects().chain(editor::zones(scene)).collect();
    let at: HashMap<ObjectId, usize> = objects.iter().map(|o| o.id).zip(0..).collect();
    let parents = &scene.world().passive.parents;
    let above: Vec<Option<usize>> = objects
        .iter()
        .map(|object| parents.get(object.id).and_then(|id| at.get(&id).copied()))
        .collect();
    let mut children = vec![Vec::new(); objects.len()];
    for (index, parent) in above.iter().enumerate() {
        if let Some(parent) = *parent {
            children[parent].push(index);
        }
    }
    let names: Vec<String> = objects.iter().map(|o| o.name.to_string()).collect();
    let mut shown = vec![false; objects.len()];
    for index in (0..objects.len()).filter(|&index| matches(&names[index], query)) {
        let mut next = Some(index);
        while let Some(index) = next.filter(|&index| !shown[index]) {
            shown[index] = true;
            next = above[index];
        }
    }
    let mut lines = Vec::new();
    // Zones cannot be added here yet, so their heading is only shown when there are some.
    let zones = (!scene.world().passive.zones.is_empty()).then_some(&zone::GROUP);
    for group in scene.catalog().groups.iter().chain(zones) {
        lines.push(Line::Heading(group));
        let roots = (0..objects.len())
            .filter(|&index| above[index].is_none() && std::ptr::eq(objects[index].group, group));
        // What is still to be listed, with its depth, the next one last.
        let mut rest: Vec<(usize, u16)> = roots.map(|index| (index, 0)).collect();
        rest.reverse();
        while let Some((index, depth)) = rest.pop() {
            if !shown[index] {
                continue;
            }
            let object = &objects[index];
            let open = (!children[index].is_empty())
                .then(|| !query.is_empty() || !folded.contains(&object.id));
            if open == Some(true) {
                let under = children[index].iter().rev();
                rest.extend(under.map(|&child| (child, depth.saturating_add(1))));
            }
            lines.push(Line::Row(Entry {
                id: object.id,
                name: names[index].clone(),
                group: object.group,
                sections: object.sections,
                depth,
                open,
            }));
        }
    }
    lines
}

/// The objects and zones that the list shows, in its order.
fn listed(lines: &[Line]) -> Vec<ObjectId> {
    let rows = lines.iter().filter_map(|line| match line {
        Line::Row(entry) => Some(entry.id),
        Line::Heading(_) => None,
    });
    rows.collect()
}

/// What marks an object that has something only one can have.
fn tag<S: EditScene>(
    scene: &S,
    id: ObjectId,
    sections: &'static [Section],
) -> Option<&'static str> {
    let mut properties = sections.iter().flat_map(|s| s.properties);
    properties.find_map(|property| match property.kind {
        PropertyKind::OnlyOne { tag, .. } => {
            (scene.value(id, property.name) == Some(Value::Flag(true))).then_some(tag)
        }
        _ => None,
    })
}

/// The sun and sky are no object of the editor: choosing their row selects nothing, which
/// shows them in the inspector. The row is marked only if it was chosen itself.
fn sun_row<S: EditScene>(ui: &mut Ui, editor: &mut Editor<S>, query: &str) {
    let id = egui::Id::unique("outliner sun chosen");
    let nothing = editor.selected().is_none();
    let chosen = nothing && ui.data(|data| data.get_temp(id).unwrap_or(false));
    let mut now = chosen;
    let found = matches("environment", query) || matches("sun", query);
    if found && row(ui, Icon::Sun, "Environment", chosen, None, 0.0).clicked() {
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

fn heading(ui: &mut Ui, title: &str) -> Response {
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().text(
        pos2(rect.left() + 10.0, rect.bottom() - 4.0),
        Align2::LEFT_BOTTOM,
        title,
        TextStyle::Small.resolve(ui.style()),
        theme::of(ui.ctx()).dim,
    );
    response
}

/// One line of the list, set in by `indent`, with `tag` in a frame at its end.
fn row(
    ui: &mut Ui,
    icon: Icon,
    name: &str,
    selected: bool,
    tag: Option<&'static str>,
    indent: f32,
) -> Response {
    let theme = theme::of(ui.ctx());
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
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
        pos2(
            rect.left() + 18.0 + indent,
            rect.center().y - icons::SIZE / 2.0,
        ),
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
