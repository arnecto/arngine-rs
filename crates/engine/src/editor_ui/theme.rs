//! The colours and sizes of the editor. The values are in one struct, so that further
//! themes are further constants.

use egui::{Color32, Context, CornerRadius, FontId, Stroke, TextStyle, vec2};

/// Height of a button or a field, in points.
pub(super) const ROW_HEIGHT: f32 = 24.0;
/// Corner radius of buttons and fields.
pub(super) const RADIUS: u8 = 5;

pub(super) struct Theme {
    pub dark: bool,
    /// Panels, bars and menus.
    pub panel: Color32,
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
    /// The Play button.
    pub play: Color32,
    pub axis_x: Color32,
    pub axis_y: Color32,
    pub axis_z: Color32,
    pub error: Color32,
}

/// Dark with a blue accent, the default.
pub(super) const GRAPHITE: Theme = Theme {
    dark: true,
    panel: Color32::from_rgb(0x1e, 0x20, 0x23),
    head: Color32::from_rgb(0x25, 0x28, 0x2c),
    field: Color32::from_rgb(0x13, 0x14, 0x16),
    line: Color32::from_rgb(0x32, 0x35, 0x3a),
    text: Color32::from_rgb(0xd9, 0xdb, 0xde),
    dim: Color32::from_rgb(0x86, 0x8b, 0x93),
    accent: Color32::from_rgb(0x3d, 0x8b, 0xfd),
    on_accent: Color32::WHITE,
    play: Color32::from_rgb(0x2e, 0x9e, 0x5b),
    axis_x: Color32::from_rgb(0xc9, 0x4b, 0x4b),
    axis_y: Color32::from_rgb(0x5a, 0x9e, 0x3f),
    axis_z: Color32::from_rgb(0x3f, 0x74, 0xc9),
    error: Color32::from_rgb(0xe0, 0x6c, 0x68),
};

/// The theme in use.
pub(super) fn current() -> &'static Theme {
    &GRAPHITE
}

impl Theme {
    /// Makes egui's own widgets look like the theme. Once, when the context is made.
    pub(super) fn install(&self, context: &Context) {
        context.set_theme(if self.dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
        context.all_styles_mut(|style| self.apply(style));
    }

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
