//! The asset browser: a folder tree, the folders and files of the index, a search and a kind
//! filter. It only reads files; a double click on a scene asks for it to be opened, and a
//! model is dragged from it into the view.

use std::collections::BTreeSet;

use egui::{
    Align2, Button, Color32, ComboBox, Rect, Response, RichText, ScrollArea, Sense, Stroke,
    TextEdit, TextStyle, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use super::console::contains;
use super::icons::{self, Icon};
use super::preview::Preview;
use super::theme;
use super::thumbnails::{Picture, Thumbnails};
use super::tree::Tree;
use crate::asset_index::{ASSETS, AssetIndex, Entry, Kind, level_name};

/// Narrower lists leave the dimensions of a model to its tooltip.
const WIDE: f32 = 460.0;
/// The widest the folder tree is, and the share of the panel it takes at most.
const TREE_WIDTH: f32 = 190.0;
const TREE_SHARE: f32 = 0.3;
/// Room on each side of the line between the tree and the list.
const TREE_GAP: f32 = 6.0;
/// Height of a row of the file list, and the side of the picture in it.
const LIST_ROW: f32 = 30.0;
const PICTURE: f32 = 28.0;
/// The side of the picture in the tooltip of a row.
const LARGE_PICTURE: f32 = 96.0;
/// Room for the size at the right end of a row.
const SIZE_WIDTH: f32 = 72.0;

const FILTERS: [(Option<Kind>, &str); 6] = [
    (None, "All kinds"),
    (Some(Kind::Model), "Models"),
    (Some(Kind::Texture), "Textures"),
    (Some(Kind::Sound), "Sounds"),
    (Some(Kind::Level), "Levels"),
    (Some(Kind::Other), "Other"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    /// By its whole path.
    Folder(String),
    /// By its place in the index.
    File(usize),
}

/// What a click on a row asks for.
enum Click {
    Enter(String),
    Open(String),
    Play(usize),
    Stop,
    Place(String),
    Map(String),
    Drag(String),
}

/// What the browser asks the editor for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Asked {
    /// To open the scene of this name.
    Open(String),
    /// To place the model at this path below `assets`.
    Place(String),
    /// To make that model the map of the level.
    Map(String),
    /// That model is being dragged, to be let go over the ground.
    Drag(String),
}

/// The path below `assets` of a model that can be placed.
fn placeable(entry: &Entry) -> Option<&str> {
    let below = entry.path.strip_prefix(ASSETS)?.strip_prefix('/')?;
    (entry.kind == Kind::Model).then_some(below)
}

/// The list: the folders and files of `folder`, or, with a search or a filter, every file
/// below it that passes. `folder` is empty for the top.
fn rows(entries: &[Entry], folder: &str, search: &str, filter: Option<Kind>) -> Vec<Row> {
    let below = entries.iter().enumerate().filter_map(|(place, entry)| {
        let rest = if folder.is_empty() {
            &entry.path
        } else {
            entry.path.strip_prefix(folder)?.strip_prefix('/')?
        };
        Some((place, entry, rest))
    });
    if !search.is_empty() || filter.is_some() {
        return below
            .filter(|(_, entry, rest)| {
                filter.is_none_or(|kind| entry.kind == kind) && contains(rest, search)
            })
            .map(|(place, ..)| Row::File(place))
            .collect();
    }
    let mut folders = BTreeSet::new();
    let mut files = Vec::new();
    for (place, _, rest) in below {
        match rest.split_once('/') {
            Some((name, _)) => {
                folders.insert((name.to_lowercase(), name));
            }
            None => files.push(Row::File(place)),
        }
    }
    let join = |name: &str| {
        if folder.is_empty() {
            name.to_string()
        } else {
            format!("{folder}/{name}")
        }
    };
    let folders = folders.into_iter().map(|(_, name)| Row::Folder(join(name)));
    folders.chain(files).collect()
}

fn bytes(size: u64) -> String {
    match size {
        0..1024 => format!("{size} B"),
        1024..0x10_0000 => format!("{:.1} KB", size as f64 / 1024.0),
        _ => format!("{:.1} MB", size as f64 / f64::from(1 << 20)),
    }
}

#[derive(Debug, Default)]
pub(super) struct Browser {
    pub(super) index: AssetIndex,
    pub(super) preview: Preview,
    folder: String,
    search: String,
    filter: Option<Kind>,
    /// The list, made for the revision of the index and the three above in `made`.
    rows: Vec<Row>,
    made: Option<(u64, Option<Kind>)>,
    made_folder: String,
    made_search: String,
    tree: Tree,
    pub(super) thumbnails: Thumbnails,
}

impl Browser {
    pub(super) fn new(index: AssetIndex) -> Self {
        let thumbnails = Thumbnails::new(index.roots().clone());
        Self {
            index,
            thumbnails,
            ..Self::default()
        }
    }

    /// Once a frame, open or not.
    pub(super) fn update(&mut self) {
        self.index.poll();
        self.preview.update();
    }

    /// The button that shows and hides the browser.
    pub(super) fn button(ui: &mut Ui, on: bool) -> bool {
        let mut button = Button::new("Assets");
        if on {
            button = button.stroke(Stroke::new(1.0, theme::of(ui.ctx()).accent));
        }
        ui.add(button).on_hover_text("Assets (B)").clicked()
    }

    /// Fills the height it is given. Returns what was asked of the editor.
    pub(super) fn show(&mut self, ui: &mut Ui) -> Option<Asked> {
        if self.index.roots() != &Default::default() {
            self.index.start();
        }
        self.thumbnails.poll(ui.ctx());
        self.header(ui);
        self.refresh();

        let area = ui.available_rect_before_wrap();
        let width = TREE_WIDTH.min(area.width() * TREE_SHARE);
        let left = area.with_max_x(area.left() + width);
        let right = area.with_min_x(left.right() + 2.0 * TREE_GAP);
        let line = Stroke::new(1.0, theme::of(ui.ctx()).line);
        ui.painter()
            .vline(left.right() + TREE_GAP, area.y_range(), line);
        let entered = ui
            .scope_builder(UiBuilder::new().max_rect(left), |ui| {
                ui.shrink_clip_rect(left);
                self.tree.show(ui, &self.folder)
            })
            .inner;
        let click = ui
            .scope_builder(UiBuilder::new().max_rect(right), |ui| {
                ui.shrink_clip_rect(right);
                self.list(ui)
            })
            .inner;
        if let Some(folder) = entered {
            self.folder = folder;
        }

        match click? {
            Click::Enter(folder) => self.folder = folder,
            Click::Open(name) => return Some(Asked::Open(name)),
            Click::Place(path) => return Some(Asked::Place(path)),
            Click::Map(path) => return Some(Asked::Map(path)),
            Click::Drag(path) => return Some(Asked::Drag(path)),
            Click::Play(place) => {
                let path = &self.index.entries().get(place)?.path;
                // Looked at again: it may have gone or become a link.
                if let Some(file) = self.index.roots().resolve(path) {
                    self.preview.play(path, file);
                }
            }
            Click::Stop => self.preview.stop(),
        }
        None
    }

    /// The file list, right of the tree.
    fn list(&mut self, ui: &mut Ui) -> Option<Click> {
        if self.rows.is_empty() {
            let why = if self.index.entries().is_empty() {
                "No files"
            } else {
                "Nothing found"
            };
            ui.weak(why);
        }
        let mut click = None;
        ScrollArea::vertical()
            .id_salt("editor asset rows")
            .auto_shrink(false)
            .show_rows(ui, LIST_ROW, self.rows.len(), |ui, shown| {
                for place in shown {
                    // Taken out so that a row can ask for a picture.
                    let row = std::mem::replace(&mut self.rows[place], Row::File(0));
                    click = self.row(ui, &row).or(click.take());
                    self.rows[place] = row;
                }
            });
        click
    }

    /// The way to the folder shown, the search and the filter.
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let mut to = None;
            if ui.button("All").clicked() {
                to = Some(0);
            }
            let mut end = 0;
            for name in self.folder.split('/').filter(|name| !name.is_empty()) {
                end += name.len() + usize::from(end > 0);
                ui.weak("/");
                if ui.button(name).clicked() {
                    to = Some(end);
                }
            }
            if let Some(end) = to {
                self.folder.truncate(end);
            }
            let search = TextEdit::singleline(&mut self.search)
                .hint_text("Search files")
                .desired_width(120.0);
            ui.add(search);
            let chosen = FILTERS.iter().find(|(kind, _)| *kind == self.filter);
            ComboBox::from_id_salt("editor asset kind")
                .selected_text(chosen.map_or("", |(_, name)| name))
                .show_ui(ui, |ui| {
                    for (kind, name) in FILTERS {
                        ui.selectable_value(&mut self.filter, kind, name);
                    }
                });
            if self.preview.silent() {
                ui.weak("No sound output");
            }
        });
    }

    /// Brings `rows` up to date.
    fn refresh(&mut self) {
        self.tree
            .refresh(self.index.entries(), self.index.revision());
        let key = (self.index.revision(), self.filter);
        if self.made == Some(key)
            && self.made_folder == self.folder
            && self.made_search == self.search
        {
            return;
        }
        // A folder that is gone gives way to the one above it.
        let entries = self.index.entries();
        while !self.folder.is_empty()
            && !entries.is_empty()
            && !entries.iter().any(|entry| {
                let rest = entry.path.strip_prefix(self.folder.as_str());
                rest.is_some_and(|rest| rest.starts_with('/'))
            })
        {
            let above = self.folder.rfind('/').unwrap_or(0);
            self.folder.truncate(above);
        }
        // The folder that is shown gets a row in the tree, once: it can be closed after.
        if self.made_folder != self.folder {
            self.tree.reveal(&self.folder);
        }
        self.rows = rows(entries, &self.folder, &self.search, self.filter);
        self.made = Some(key);
        self.made_folder.clone_from(&self.folder);
        self.made_search.clone_from(&self.search);
    }

    fn row(&mut self, ui: &mut Ui, row: &Row) -> Option<Click> {
        let theme = theme::of(ui.ctx());
        let size = vec2(ui.available_width(), LIST_ROW);
        // Only a model can be dragged; elsewhere a drag scrolls the list.
        let draggable = matches!(row, Row::File(place)
            if self.index.entries().get(*place).and_then(placeable).is_some());
        let sense = if draggable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let (rect, response) = ui.allocate_exact_size(size, sense);
        if response.hovered() {
            let fill = ui.visuals().widgets.hovered.weak_bg_fill;
            ui.painter().rect_filled(rect, 4.0, fill);
        }
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + 14.0, rect.center().y),
            vec2(icons::SIZE, icons::SIZE),
        );
        let text = |ui: &Ui, clip: Rect, at, align, text: &str, color: Color32| {
            let font = TextStyle::Body.resolve(ui.style());
            ui.painter()
                .with_clip_rect(clip)
                .text(at, align, text, font, color);
        };
        let name_at = pos2(rect.left() + 34.0, rect.center().y);
        let label = |response: &Response, name: &str| {
            response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, name));
        };
        let place = match row {
            Row::Folder(path) => {
                let name = path.rsplit('/').next().unwrap_or(path);
                label(&response, name);
                icons::paint(ui.painter(), icon_rect, Icon::Open, theme.dim);
                text(ui, rect, name_at, Align2::LEFT_CENTER, name, theme.text);
                return response.clicked().then(|| Click::Enter(path.clone()));
            }
            Row::File(place) => *place,
        };
        let entry = self.index.entries().get(place)?;
        let (texture, failed) = match self.thumbnails.of(entry) {
            Picture::Ready(texture) => (Some(texture.id()), None),
            Picture::Failed(why) => (None, Some(why.as_str())),
            Picture::None => (None, None),
        };
        let picture_rect = Rect::from_center_size(icon_rect.center(), vec2(PICTURE, PICTURE));
        // A file without a picture is marked by the colour of its icon.
        let icon_color = if failed.is_some() {
            theme.error
        } else {
            theme.dim
        };
        // In a search the folder tells files of one name apart.
        let name = if self.search.is_empty() && self.filter.is_none() {
            entry.name()
        } else {
            let below = entry.path.strip_prefix(self.folder.as_str());
            below.map_or(entry.path.as_str(), |rest| rest.trim_start_matches('/'))
        };
        label(&response, name);

        let model = self.index.model(entry);
        let (detail, color) = match (entry.kind, model) {
            (Kind::Model, None) => ("reading".to_string(), theme.dim),
            (Kind::Model, Some(Err(_))) => ("does not load".to_string(), theme.error),
            (Kind::Model, Some(Ok(facts))) => {
                let mut detail = format!("{} tris", facts.triangles);
                if let Some(s) = facts.size.filter(|_| rect.width() >= WIDE) {
                    detail += &format!("  {:.2} × {:.2} × {:.2} m", s.x, s.y, s.z);
                }
                if facts.warnings.is_empty() {
                    (detail, theme.dim)
                } else {
                    (detail, theme.warning)
                }
            }
            _ => (String::new(), theme.dim),
        };
        let size_at = pos2(rect.right() - 6.0, rect.center().y);
        let detail_right = rect.right() - SIZE_WIDTH;
        let font = TextStyle::Body.resolve(ui.style());
        let shown = ui.painter().text(
            pos2(detail_right, rect.center().y),
            Align2::RIGHT_CENTER,
            &detail,
            font,
            color,
        );
        let name_clip = rect.with_max_x(shown.left() - 8.0);
        let name_color = if color == theme.error {
            theme.error
        } else {
            theme.text
        };
        text(
            ui,
            name_clip,
            name_at,
            Align2::LEFT_CENTER,
            name,
            name_color,
        );
        let size = bytes(entry.size);
        text(ui, rect, size_at, Align2::RIGHT_CENTER, &size, theme.dim);

        // Which has a place of its own in the level.
        let map = model
            .and_then(|state| state.as_ref().ok())
            .and_then(|facts| facts.map);
        let mut click = None;
        if entry.kind == Kind::Sound {
            let playing = self.preview.current() == Some(entry.path.as_str());
            let (icon, hint) = if playing {
                (Icon::Stop, "Stop")
            } else {
                (Icon::Play, "Play")
            };
            let button = rect.with_max_x(rect.left() + 28.0);
            let button = ui.interact(button, response.id.with("play"), Sense::click());
            label(&button, hint);
            let color = if button.hovered() || playing {
                theme.text
            } else {
                theme.dim
            };
            icons::paint(ui.painter(), icon_rect, icon, color);
            if button.on_hover_text(hint).clicked() {
                click = Some(if playing {
                    Click::Stop
                } else {
                    Click::Play(place)
                });
            }
        } else if let Some(path) = placeable(entry) {
            let button = rect.with_max_x(rect.left() + 28.0);
            let button = ui.interact(button, response.id.with("place"), Sense::click());
            let hint = if map.is_some() {
                "Make it the map of the level"
            } else {
                "Place in the level"
            };
            label(&button, if map.is_some() { "Map" } else { "Place" });
            match texture {
                Some(texture) => {
                    paint_picture(ui, texture, picture_rect);
                    if button.hovered() {
                        let back = theme.panel.gamma_multiply(0.7);
                        ui.painter().rect_filled(picture_rect, 4.0, back);
                        icons::paint(ui.painter(), icon_rect, Icon::Plus, theme.text);
                    }
                }
                None if button.hovered() => {
                    icons::paint(ui.painter(), icon_rect, Icon::Plus, theme.text);
                }
                None => icons::paint(ui.painter(), icon_rect, Icon::Cube, icon_color),
            }
            if button.on_hover_text(hint).clicked() || response.double_clicked() {
                click = Some(if map.is_some() {
                    Click::Map(path.to_string())
                } else {
                    Click::Place(path.to_string())
                });
            }
            if response.drag_started_by(egui::PointerButton::Primary) {
                click = Some(Click::Drag(path.to_string()));
            }
        } else {
            let icon = match entry.kind {
                Kind::Model => Icon::Cube,
                Kind::Texture => Icon::Picture,
                Kind::Level => Icon::Flag,
                Kind::Sound | Kind::Other => Icon::File,
            };
            match texture {
                Some(texture) => paint_picture(ui, texture, picture_rect),
                None => icons::paint(ui.painter(), icon_rect, icon, icon_color),
            }
        }
        if response.double_clicked()
            && entry.kind == Kind::Level
            && let Some(name) = level_name(&entry.path)
        {
            click = Some(Click::Open(name.to_string()));
        }
        response.on_hover_ui(|ui| {
            ui.label(entry.path.as_str());
            if let Some(texture) = texture {
                ui.image((texture, vec2(LARGE_PICTURE, LARGE_PICTURE)));
            }
            if let Some(why) = failed {
                ui.label(RichText::new(format!("No picture: {why}")).color(theme.error));
            }
            match model {
                Some(Err(error)) => {
                    ui.label(RichText::new(error).color(theme.error));
                }
                Some(Ok(facts)) => {
                    if let Some(s) = facts.size {
                        ui.label(format!("{:.2} × {:.2} × {:.2} m", s.x, s.y, s.z));
                    }
                    if facts.collision > 0 {
                        ui.label(format!("{} tris only to collide with", facts.collision));
                    }
                    if let Some(map) = facts.map {
                        ui.label(format!(
                            "Map with start points: {}, zones: {}",
                            map.starts, map.zones
                        ));
                    }
                    for warning in &facts.warnings {
                        ui.label(RichText::new(warning).color(theme.warning));
                    }
                }
                None => {}
            }
            if entry.kind == Kind::Level {
                ui.label("Double click to open");
            }
            if placeable(entry).is_some() {
                ui.label(if map.is_some() {
                    "Double click to make it the map of the level"
                } else {
                    "Drag into the view or double click to place"
                });
            }
        });
        click
    }
}

fn paint_picture(ui: &Ui, texture: egui::TextureId, rect: Rect) {
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture, rect, whole, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, kind: Kind) -> Entry {
        Entry {
            path: path.to_string(),
            kind,
            size: 1,
            stamp: 0,
        }
    }

    #[test]
    fn folders_come_first_and_a_search_or_a_filter_looks_below() {
        let entries = [
            entry("assets/a.txt", Kind::Other),
            entry("assets/models/Robot.glb", Kind::Model),
            entry("assets/sounds/robot.wav", Kind::Sound),
            entry("scenes/yard.json", Kind::Level),
        ];
        let folder = |path: &str| Row::Folder(path.to_string());
        let list = |at, search, filter| rows(&entries, at, search, filter);
        assert_eq!(list("", "", None), [folder("assets"), folder("scenes")]);
        assert_eq!(
            list("assets", "", None),
            [
                folder("assets/models"),
                folder("assets/sounds"),
                Row::File(0)
            ]
        );
        assert_eq!(list("", "ROBOT", None), [Row::File(1), Row::File(2)]);
        assert_eq!(list("", "robot", Some(Kind::Sound)), [Row::File(2)]);
        assert_eq!(list("", "", Some(Kind::Level)), [Row::File(3)]);
        assert_eq!(list("scenes", "robot", None), []);
        assert_eq!(list("assets", "sounds/", None), [Row::File(2)]);
    }

    #[test]
    fn sizes_are_short() {
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1536), "1.5 KB");
        assert_eq!(bytes(3 << 20), "3.0 MB");
    }
}
