//! The colours and sizes of the editor. The values are in one struct, so that further
//! themes are further constants.

use egui::{Color32, Context, CornerRadius, FontId, Stroke, TextStyle, vec2};

use crate::editor_settings::ThemeName;

/// Height of a button or a field, in points.
pub(super) const ROW_HEIGHT: f32 = 24.0;
/// Corner radius of buttons and fields.
pub(super) const RADIUS: u8 = 5;

/// Colours that are the same in every theme.
const PLAY: Color32 = Color32::from_rgb(0x2e, 0x9e, 0x5b);
const STOP: Color32 = Color32::from_rgb(0xd9, 0x53, 0x4f);
const AXIS_X: Color32 = Color32::from_rgb(0xc9, 0x4b, 0x4b);
const AXIS_Y: Color32 = Color32::from_rgb(0x5a, 0x9e, 0x3f);
const AXIS_Z: Color32 = Color32::from_rgb(0x3f, 0x74, 0xc9);

pub(super) struct Theme {
    pub dark: bool,
    /// Panels, bars and menus.
    pub panel: Color32,
    /// Cards over the 3D view: `panel`, a little see-through (premultiplied alpha).
    pub float: Color32,
    /// Section headers, boxed buttons and hovered rows.
    pub head: Color32,
    /// Text and number fields.
    pub field: Color32,
    /// Borders and separators.
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
    /// Text on the accent colour.
    pub on_accent: Color32,
    /// The Play button and the frame while playing.
    pub play: Color32,
    /// The Stop button.
    pub stop: Color32,
    pub axis_x: Color32,
    pub axis_y: Color32,
    pub axis_z: Color32,
    pub error: Color32,
    pub warning: Color32,
}

/// Dark with a blue accent, the default.
const GRAPHITE: Theme = Theme {
    dark: true,
    panel: Color32::from_rgb(0x1e, 0x20, 0x23),
    float: Color32::from_rgba_premultiplied(28, 30, 33, 237),
    head: Color32::from_rgb(0x25, 0x28, 0x2c),
    field: Color32::from_rgb(0x13, 0x14, 0x16),
    line: Color32::from_rgb(0x32, 0x35, 0x3a),
    text: Color32::from_rgb(0xd9, 0xdb, 0xde),
    dim: Color32::from_rgb(0x86, 0x8b, 0x93),
    accent: Color32::from_rgb(0x3d, 0x8b, 0xfd),
    on_accent: Color32::WHITE,
    play: PLAY,
    stop: STOP,
    axis_x: AXIS_X,
    axis_y: AXIS_Y,
    axis_z: AXIS_Z,
    error: Color32::from_rgb(0xe0, 0x6c, 0x68),
    warning: Color32::from_rgb(0xd9, 0xa4, 0x41),
};

/// Blue grey with an orange accent.
const SLATE: Theme = Theme {
    dark: true,
    panel: Color32::from_rgb(0x24, 0x29, 0x35),
    float: Color32::from_rgba_premultiplied(33, 38, 49, 237),
    head: Color32::from_rgb(0x2d, 0x33, 0x42),
    field: Color32::from_rgb(0x18, 0x1c, 0x25),
    line: Color32::from_rgb(0x39, 0x40, 0x52),
    text: Color32::from_rgb(0xdc, 0xe0, 0xea),
    dim: Color32::from_rgb(0x8c, 0x95, 0xa9),
    accent: Color32::from_rgb(0xf0, 0x8c, 0x3a),
    on_accent: Color32::from_rgb(0x16, 0x18, 0x1d),
    play: PLAY,
    stop: STOP,
    axis_x: AXIS_X,
    axis_y: AXIS_Y,
    axis_z: AXIS_Z,
    error: Color32::from_rgb(0xe8, 0x74, 0x70),
    warning: Color32::from_rgb(0xe3, 0xc0, 0x5c),
};

const LIGHT: Theme = Theme {
    dark: false,
    panel: Color32::from_rgb(0xf4, 0xf5, 0xf7),
    float: Color32::from_rgba_premultiplied(233, 234, 236, 240),
    head: Color32::from_rgb(0xe8, 0xea, 0xee),
    field: Color32::WHITE,
    line: Color32::from_rgb(0xd0, 0xd3, 0xd9),
    text: Color32::from_rgb(0x1f, 0x23, 0x29),
    dim: Color32::from_rgb(0x6b, 0x71, 0x7c),
    accent: Color32::from_rgb(0x25, 0x63, 0xeb),
    on_accent: Color32::WHITE,
    play: PLAY,
    stop: STOP,
    axis_x: AXIS_X,
    axis_y: AXIS_Y,
    axis_z: AXIS_Z,
    error: Color32::from_rgb(0xc0, 0x39, 0x2b),
    warning: Color32::from_rgb(0x8a, 0x5a, 0x00),
};

/// Where the context remembers which theme it was given.
fn installed_id() -> egui::Id {
    egui::Id::unique("editor theme")
}

/// The theme the context was last given.
pub(super) fn installed(context: &Context) -> ThemeName {
    context.data(|data| data.get_temp(installed_id()).unwrap_or_default())
}

/// The colours to draw with.
pub(super) fn of(context: &Context) -> &'static Theme {
    named(installed(context))
}

fn named(name: ThemeName) -> &'static Theme {
    match name {
        ThemeName::Graphite => &GRAPHITE,
        ThemeName::Slate => &SLATE,
        ThemeName::Light => &LIGHT,
    }
}

/// Makes egui's own widgets look like the theme.
pub(super) fn install(context: &Context, name: ThemeName) {
    let theme = named(name);
    context.data_mut(|data| data.insert_temp(installed_id(), name));
    context.set_theme(if theme.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    context.all_styles_mut(|style| theme.apply(style));
}

impl Theme {
    fn apply(&self, style: &mut egui::Style) {
        let visuals = &mut style.visuals;
        visuals.dark_mode = self.dark;
        visuals.panel_fill = self.panel;
        visuals.window_fill = self.panel;
        visuals.window_stroke = Stroke::new(1.0, self.line);
        visuals.extreme_bg_color = self.field;
        visuals.text_edit_bg_color = Some(self.field);
        visuals.weak_text_color = Some(self.dim);
        visuals.error_fg_color = self.error;
        visuals.warn_fg_color = self.warning;
        visuals.selection.bg_fill = self.accent;
        visuals.selection.stroke = Stroke::new(1.0, self.on_accent);
        visuals.slider_trailing_fill = true;
        let widgets = &mut visuals.widgets;
        for (widget, fill, border) in [
            (&mut widgets.noninteractive, self.panel, self.line),
            (&mut widgets.inactive, self.head, Color32::TRANSPARENT),
            (&mut widgets.hovered, self.line, self.dim),
            (&mut widgets.active, self.line, self.accent),
            (&mut widgets.open, self.line, self.line),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::new(1.0, border);
            widget.fg_stroke.color = self.text;
            widget.corner_radius = CornerRadius::same(RADIUS);
        }
        // The slider's rail and handle are drawn with this fill.
        widgets.inactive.bg_fill = self.line;

        style.spacing.item_spacing = vec2(6.0, 5.0);
        style.spacing.button_padding = vec2(8.0, 3.0);
        style.spacing.interact_size.y = ROW_HEIGHT;
        for (text_style, size) in [
            (TextStyle::Small, 11.0),
            (TextStyle::Body, 13.0),
            (TextStyle::Button, 13.0),
            (TextStyle::Heading, 15.0),
        ] {
            style
                .text_styles
                .insert(text_style, FontId::proportional(size));
        }
    }
}
