//! The editor's own widgets: buttons with icons, sections, labelled fields, tagged
//! numbers and segmented choices.

use egui::{
    Align2, Color32, CornerRadius, Frame, Margin, Response, Sense, Stroke, StrokeKind, TextStyle,
    Ui, Widget, WidgetInfo, pos2, vec2,
};

use super::icons::{self, Icon};
use super::theme::{self, RADIUS, ROW_HEIGHT};

/// Gap between an icon and its label, and between tagged numbers.
const GAP: f32 = 6.0;
/// Width of the label column of a field.
const LABEL_WIDTH: f32 = 70.0;
/// Narrower fields put the label above the control.
const WIDE: f32 = 250.0;
/// Width of the coloured tag before a number.
const TAG_WIDTH: f32 = 16.0;
/// Narrower numbers go one below another instead of side by side.
const MIN_NUMBER_WIDTH: f32 = 44.0;

/// A button with an icon and, unless the label is empty, a text.
pub(super) struct IconButton<'a> {
    icon: Icon,
    label: &'a str,
    /// Has a background when the pointer is elsewhere too.
    boxed: bool,
    min_width: f32,
    /// A background of its own, with white content.
    fill: Option<Color32>,
    /// Content at the left edge rather than in the middle, for menu entries.
    left: bool,
    /// Shown with the accent colour: the tool or option in use.
    on: bool,
    sense: Sense,
}

impl<'a> IconButton<'a> {
    pub(super) fn new(icon: Icon, label: &'a str) -> Self {
        Self {
            icon,
            label,
            boxed: false,
            min_width: 0.0,
            fill: None,
            left: false,
            on: false,
            sense: Sense::click(),
        }
    }

    /// Clicked with the pointer only: Tab does not reach it.
    pub(super) fn unfocusable(mut self) -> Self {
        self.sense = Sense::CLICK;
        self
    }

    pub(super) fn boxed(mut self) -> Self {
        self.boxed = true;
        self
    }

    pub(super) fn fill(mut self, fill: Color32) -> Self {
        self.fill = Some(fill);
        self
    }

    pub(super) fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub(super) fn align_left(mut self) -> Self {
        self.left = true;
        self
    }

    pub(super) fn min_width(mut self, width: f32) -> Self {
        self.min_width = width;
        self
    }
}

impl Widget for IconButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let font = TextStyle::Button.resolve(ui.style());
        let text = (!self.label.is_empty()).then(|| {
            ui.painter()
                .layout_no_wrap(self.label.to_owned(), font, Color32::PLACEHOLDER)
        });
        let text_width = text.as_ref().map_or(0.0, |text| GAP + text.size().x);
        let content = icons::SIZE + text_width;
        let width = (content + 2.0 * GAP).max(self.min_width);
        let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), self.sense);
        let enabled = ui.is_enabled();
        response
            .widget_info(|| WidgetInfo::selected(egui::Role::Button, enabled, self.on, self.label));
        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact(&response);
            let hovered = enabled && response.hovered();
            let theme = theme::of(ui.ctx());
            let fill = self.fill.or(self.on.then_some(theme.accent));
            let background = match fill {
                Some(fill) if hovered => Some(fill.lerp_to_gamma(Color32::WHITE, 0.12)),
                Some(fill) => Some(fill),
                None => (self.boxed || hovered).then_some(visuals.weak_bg_fill),
            };
            if let Some(background) = background {
                ui.painter()
                    .rect_filled(rect, visuals.corner_radius, background);
            }
            let color = if self.on {
                theme.on_accent
            } else if self.fill.is_some() {
                Color32::WHITE
            } else {
                theme.text
            };
            let left = if self.left {
                rect.left() + GAP
            } else {
                rect.center().x - content / 2.0
            };
            let icon_rect = egui::Rect::from_min_size(
                pos2(left, rect.center().y - icons::SIZE / 2.0),
                vec2(icons::SIZE, icons::SIZE),
            );
            icons::paint(ui.painter(), icon_rect, self.icon, color);
            if let Some(text) = text {
                let at = pos2(
                    icon_rect.right() + GAP,
                    rect.center().y - text.size().y / 2.0,
                );
                ui.painter().galley(at, text, color);
            }
        }
        response
    }
}

/// A section of the inspector under a header that folds it. Whether it is open does not
/// depend on the selected object.
pub(super) fn section(ui: &mut Ui, title: &'static str, add: impl FnOnce(&mut Ui)) {
    let theme = theme::of(ui.ctx());
    let id = egui::Id::unique(("editor section", title));
    let mut open = ui.data(|data| data.get_temp(id).unwrap_or(true));
    let size = vec2(ui.available_width(), ROW_HEIGHT + 2.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(egui::Role::DisclosureTriangle, enabled, title));
    if response.clicked() {
        open = !open;
        ui.data_mut(|data| data.insert_temp(id, open));
    }
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::ZERO, theme.head);
    let chevron = egui::Rect::from_center_size(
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
        ui.push_id(title, |ui| {
            Frame::NONE
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    add(ui);
                });
        });
    }
}

/// A control with its label to the left, or above it in a narrow panel.
pub(super) fn field(ui: &mut Ui, label: &str, hint: &str, add: impl FnOnce(&mut Ui)) {
    let dim = theme::of(ui.ctx()).dim;
    if ui.available_width() >= WIDE {
        ui.horizontal(|ui| {
            let (rect, response) =
                ui.allocate_exact_size(vec2(LABEL_WIDTH, ROW_HEIGHT), Sense::hover());
            ui.painter().text(
                rect.left_center(),
                Align2::LEFT_CENTER,
                label,
                TextStyle::Body.resolve(ui.style()),
                dim,
            );
            response.on_hover_text(hint);
            ui.vertical(add);
        });
    } else {
        ui.colored_label(dim, label).on_hover_text(hint);
        add(ui);
    }
}

/// The coloured letter before a number.
pub(super) struct Tag {
    pub letter: &'static str,
    pub color: Color32,
    pub hint: &'static str,
}

/// Three tagged number fields, side by side if they fit. `add` draws number `index` with
/// the given size.
pub(super) fn triple(ui: &mut Ui, tags: [Tag; 3], mut add: impl FnMut(&mut Ui, usize, egui::Vec2)) {
    let available = ui.available_width();
    let beside = (available - 2.0 * GAP) / 3.0 - TAG_WIDTH;
    let stacked = beside < MIN_NUMBER_WIDTH;
    let width = if stacked {
        available - TAG_WIDTH
    } else {
        beside
    };
    let mut row = |ui: &mut Ui| {
        for (index, tag) in tags.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                tag_box(ui, tag);
                number_style(ui);
                add(ui, index, vec2(width, ROW_HEIGHT));
            });
        }
    };
    if stacked {
        ui.vertical(row);
    } else {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            row(ui);
        });
    }
}

/// One tagged number field across the width.
pub(super) fn single(ui: &mut Ui, tag: Tag, add: impl FnOnce(&mut Ui, egui::Vec2)) {
    let width = ui.available_width() - TAG_WIDTH;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        tag_box(ui, &tag);
        number_style(ui);
        add(ui, vec2(width, ROW_HEIGHT));
    });
}

fn tag_box(ui: &mut Ui, tag: &Tag) {
    let (rect, response) = ui.allocate_exact_size(vec2(TAG_WIDTH, ROW_HEIGHT), Sense::hover());
    let corners = CornerRadius {
        nw: RADIUS,
        sw: RADIUS,
        ne: 0,
        se: 0,
    };
    ui.painter().rect_filled(rect, corners, tag.color);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        tag.letter,
        TextStyle::Small.resolve(ui.style()),
        Color32::WHITE,
    );
    response.on_hover_text(tag.hint);
}

/// Makes number fields of this `Ui` look like fields rather than buttons.
pub(super) fn number_style(ui: &mut Ui) {
    let theme = theme::of(ui.ctx());
    ui.spacing_mut().button_padding.x = 3.0;
    let inactive = &mut ui.visuals_mut().widgets.inactive;
    inactive.weak_bg_fill = theme.field;
    inactive.bg_stroke = Stroke::new(1.0, theme.line);
}

/// One button per option in a common box; the chosen one has the accent colour. `label`
/// is what the button shows, `hint` what hovering it tells.
pub(super) fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    value: &mut T,
    options: &[T],
    label: impl Fn(T) -> &'static str,
    hint: impl Fn(T) -> &'static str,
) {
    let theme = theme::of(ui.ctx());
    let size = vec2(ui.available_width(), ROW_HEIGHT);
    let (rect, whole) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(RADIUS),
        theme.field,
        Stroke::new(1.0, theme.line),
        StrokeKind::Inside,
    );
    let inside = rect.shrink(2.0);
    let width = inside.width() / options.len().max(1) as f32;
    let mut left = inside.left();
    for (index, &option) in options.iter().enumerate() {
        let segment =
            egui::Rect::from_min_size(pos2(left, inside.top()), vec2(width, inside.height()));
        left += width;
        let response = ui.interact(segment, whole.id.with(index), Sense::click());
        if response.clicked() {
            *value = option;
        }
        let selected = *value == option;
        let enabled = ui.is_enabled();
        response.widget_info(|| {
            WidgetInfo::selected(egui::Role::Button, enabled, selected, label(option))
        });
        let color = if selected {
            ui.painter()
                .rect_filled(segment, CornerRadius::same(4), theme.accent);
            theme.on_accent
        } else if response.hovered() {
            theme.text
        } else {
            theme.dim
        };
        ui.painter().with_clip_rect(segment).text(
            segment.center(),
            Align2::CENTER_CENTER,
            label(option),
            TextStyle::Button.resolve(ui.style()),
            color,
        );
        response.on_hover_text(hint(option));
    }
}
