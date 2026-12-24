//! The folder tree beside the file list of the asset browser. It is made from the paths of
//! the index's files, so a folder without a file below it is not in it. It is built again
//! only when the files change, and only the rows in sight are drawn.

use std::collections::{BTreeSet, HashSet};

use egui::{Align2, Rect, ScrollArea, Sense, TextStyle, Ui, WidgetInfo, pos2, vec2};

use super::icons::{self, Icon};
use super::theme::{self, ROW_HEIGHT};
use crate::asset_index::Entry;

/// How far a folder is set in from the one above it.
const INDENT: f32 = 12.0;

#[derive(Debug, PartialEq, Eq)]
struct Node {
    /// The whole path.
    path: String,
    /// 0 for a top folder.
    depth: usize,
    /// Whether there are folders in it.
    parent: bool,
}

/// Every folder, each followed by those in it, in the order of the names, not minding
/// capitals.
fn nodes(entries: &[Entry]) -> Vec<Node> {
    let mut folders: BTreeSet<Vec<(String, &str)>> = BTreeSet::new();
    let mut last = "";
    for entry in entries {
        let Some((folder, _)) = entry.path.rsplit_once('/') else {
            continue;
        };
        // Files of one folder mostly come one after another.
        if folder == last {
            continue;
        }
        last = folder;
        let mut way = Vec::new();
        for name in folder.split('/') {
            way.push((name.to_lowercase(), name));
            if !folders.contains(&way) {
                folders.insert(way.clone());
            }
        }
    }
    let mut nodes: Vec<Node> = Vec::with_capacity(folders.len());
    for way in folders {
        let depth = way.len() - 1;
        if let Some(above) = nodes.last_mut() {
            above.parent |= depth > above.depth;
        }
        let names: Vec<&str> = way.into_iter().map(|(_, name)| name).collect();
        nodes.push(Node {
            path: names.join("/"),
            depth,
            parent: false,
        });
    }
    nodes
}

#[derive(Debug, Default)]
pub(super) struct Tree {
    nodes: Vec<Node>,
    /// The folders that are not as they begin: the top ones open, the others closed.
    toggled: HashSet<String>,
    /// The places in `nodes` of the rows of the tree.
    shown: Vec<usize>,
    /// The revision of the index that `nodes` were made from.
    made: Option<u64>,
}

impl Tree {
    /// Brings the folders up to date with the files of `revision`.
    pub(super) fn refresh(&mut self, entries: &[Entry], revision: u64) {
        if self.made != Some(revision) {
            self.made = Some(revision);
            self.nodes = nodes(entries);
            self.unfold();
        }
    }

    fn open(&self, node: &Node) -> bool {
        (node.depth == 0) != self.toggled.contains(&node.path)
    }

    /// Lists the rows: every folder whose folders above are all open.
    fn unfold(&mut self) {
        let mut shown = std::mem::take(&mut self.shown);
        shown.clear();
        // Folders deeper than this are in a closed one.
        let mut limit = usize::MAX;
        for (place, node) in self.nodes.iter().enumerate() {
            if node.depth > limit {
                continue;
            }
            limit = if self.open(node) {
                usize::MAX
            } else {
                node.depth
            };
            shown.push(place);
        }
        self.shown = shown;
    }

    /// Opens the folders above `folder`, so that it has a row.
    pub(super) fn reveal(&mut self, folder: &str) {
        for (depth, (end, _)) in folder.match_indices('/').enumerate() {
            let above = &folder[..end];
            if depth == 0 {
                self.toggled.remove(above);
            } else {
                self.toggled.insert(above.to_string());
            }
        }
        self.unfold();
    }

    /// Fills `ui`, with the row of `current` marked. Returns the folder that was clicked.
    pub(super) fn show(&mut self, ui: &mut Ui, current: &str) -> Option<String> {
        let mut entered = None;
        let mut toggle = None;
        ScrollArea::vertical()
            .id_salt("editor asset folders")
            .auto_shrink(false)
            .show_rows(ui, ROW_HEIGHT, self.shown.len(), |ui, rows| {
                for &place in &self.shown[rows] {
                    let node = &self.nodes[place];
                    match self.row(ui, node, node.path == current) {
                        Some(true) => toggle = Some(place),
                        Some(false) => entered = Some(node.path.clone()),
                        None => {}
                    }
                }
            });
        if let Some(node) = toggle.and_then(|place| self.nodes.get(place)) {
            if !self.toggled.remove(&node.path) {
                self.toggled.insert(node.path.clone());
            }
            self.unfold();
        }
        entered
    }

    /// One row. `Some(true)` asks to open or close the folder, `Some(false)` to show it.
    fn row(&self, ui: &mut Ui, node: &Node, current: bool) -> Option<bool> {
        let theme = theme::of(ui.ctx());
        let size = vec2(ui.available_width(), ROW_HEIGHT);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let name = node.path.rsplit('/').next().unwrap_or(&node.path);
        response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, name));
        if current {
            let fill = ui.visuals().selection.bg_fill;
            ui.painter().rect_filled(rect, 4.0, fill);
        } else if response.hovered() {
            let fill = ui.visuals().widgets.hovered.weak_bg_fill;
            ui.painter().rect_filled(rect, 4.0, fill);
        }
        let left = rect.left() + node.depth as f32 * INDENT;
        let icon = |at: f32| {
            let centre = pos2(left + at, rect.center().y);
            Rect::from_center_size(centre, vec2(icons::SIZE, icons::SIZE))
        };
        let mut asked = response.clicked().then_some(false);
        if node.parent {
            let open = self.open(node);
            let chevron = rect.with_min_x(left).with_max_x(left + 16.0);
            let button = ui.interact(chevron, response.id.with("fold"), Sense::click());
            let label = if open { "Close folder" } else { "Open folder" };
            button.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, label));
            let (picture, color) = if open {
                (Icon::ChevronDown, theme.dim)
            } else {
                (Icon::ChevronRight, theme.dim)
            };
            let color = if button.hovered() { theme.text } else { color };
            icons::paint(ui.painter(), icon(8.0), picture, color);
            if button.clicked() {
                asked = Some(true);
            }
        }
        icons::paint(ui.painter(), icon(26.0), Icon::Open, theme.dim);
        ui.painter().with_clip_rect(rect).text(
            pos2(left + 38.0, rect.center().y),
            Align2::LEFT_CENTER,
            name,
            TextStyle::Body.resolve(ui.style()),
            theme.text,
        );
        response.on_hover_text(node.path.as_str());
        asked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_index::Kind;

    fn entry(path: &str) -> Entry {
        Entry {
            path: path.to_string(),
            kind: Kind::Other,
            size: 1,
            stamp: 0,
        }
    }

    fn paths(tree: &Tree) -> Vec<&str> {
        let shown = tree.shown.iter();
        shown
            .map(|&place| tree.nodes[place].path.as_str())
            .collect()
    }

    #[test]
    fn folders_follow_their_parents_and_open_and_close() {
        // In the order of the index, where `a b` comes before `a/`.
        let entries = [
            entry("assets/a b/x"),
            entry("assets/a/deep/er/x"),
            entry("assets/a/x"),
            entry("assets/B/x"),
            entry("assets/x"),
            entry("scenes/yard.json"),
        ];
        let mut tree = Tree::default();
        tree.refresh(&entries, 1);
        let all: Vec<(&str, usize, bool)> = tree
            .nodes
            .iter()
            .map(|node| (node.path.as_str(), node.depth, node.parent))
            .collect();
        assert_eq!(
            all,
            [
                ("assets", 0, true),
                ("assets/a", 1, true),
                ("assets/a/deep", 2, true),
                ("assets/a/deep/er", 3, false),
                ("assets/a b", 1, false),
                ("assets/B", 1, false),
                ("scenes", 0, false),
            ]
        );
        let top = ["assets", "assets/a", "assets/a b", "assets/B", "scenes"];
        assert_eq!(paths(&tree), top);
        tree.reveal("assets/a/deep/er");
        assert_eq!(paths(&tree).len(), 7);
        tree.toggled.insert("assets".to_string());
        tree.unfold();
        assert_eq!(paths(&tree), ["assets", "scenes"]);
        // Open folders stay open when the files change.
        tree.reveal("assets/a/x");
        tree.refresh(&entries[..3], 2);
        assert_eq!(
            paths(&tree),
            [
                "assets",
                "assets/a",
                "assets/a/deep",
                "assets/a/deep/er",
                "assets/a b"
            ]
        );
    }

    #[test]
    fn a_folder_without_a_change_of_the_files_is_not_built_again() {
        let mut tree = Tree::default();
        tree.refresh(&[entry("assets/x")], 1);
        tree.refresh(&[entry("scenes/x")], 1);
        assert_eq!(paths(&tree), ["assets"]);
    }
}
