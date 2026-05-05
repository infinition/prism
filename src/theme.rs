use egui::{Color32, CornerRadius, Visuals, Stroke, Style};

pub const BG_DARK: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);
pub const BG_PANEL: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x1e);
pub const BG_WIDGET: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
pub const BG_HOVER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xe0, 0xe0, 0xe0);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0xa0, 0xa0, 0xa0);
pub const ACCENT: Color32 = Color32::from_rgb(0x2d, 0x5a, 0xf5);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(0x41, 0x69, 0xe1);
pub const GREEN: Color32 = Color32::from_rgb(0x00, 0xb8, 0x94);
pub const CHART_BG: Color32 = Color32::from_rgb(0x0a, 0x0f, 0x1c);
pub const CHART_BAR_BG: Color32 = Color32::from_rgb(0x1a, 0x23, 0x32);
pub const CHART_TEXT: Color32 = Color32::from_rgb(0xe8, 0xee, 0xf8);
pub const CHART_VALUE: Color32 = Color32::from_rgb(0x9f, 0xb3, 0xce);
pub const BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
pub const LIVE_BG: Color32 = Color32::from_rgb(0x11, 0x16, 0x1f);
pub const MODULE_BG: Color32 = Color32::from_rgb(0x13, 0x20, 0x16);
pub const MODULE_TEXT: Color32 = Color32::from_rgb(0x00, 0xe6, 0xa8);
pub const MODULE_BORDER: Color32 = Color32::from_rgb(0x2a, 0x4a, 0x2a);

pub fn color_for_ratio(r: f32) -> Color32 {
    if r >= 0.8 { Color32::from_rgb(0xff, 0x47, 0x57) }
    else if r >= 0.6 { Color32::from_rgb(0xff, 0xa7, 0x26) }
    else if r >= 0.4 { Color32::from_rgb(0xff, 0xcc, 0x02) }
    else if r >= 0.25 { Color32::from_rgb(0x42, 0xa5, 0xf5) }
    else if r >= 0.1 { Color32::from_rgb(0x2e, 0xd5, 0x73) }
    else { Color32::from_rgb(0x6c, 0x7b, 0x7f) }
}

pub fn live_color(kind: &str) -> Color32 {
    match kind {
        "created" | "Create" => Color32::from_rgb(0x36, 0xc2, 0x75),
        "modified" | "Modify" => ACCENT,
        "moved" | "Rename" => Color32::from_rgb(0xf7, 0xb5, 0x00),
        "deleted" | "Remove" => Color32::from_rgb(0xff, 0x47, 0x57),
        _ => TEXT_PRIMARY,
    }
}

pub fn setup_style(ctx: &egui::Context) {
    let mut style = Style::default();
    let mut visuals = Visuals::dark();

    visuals.panel_fill = BG_DARK;
    visuals.window_fill = BG_DARK;
    visuals.extreme_bg_color = BG_PANEL;
    visuals.faint_bg_color = Color32::from_rgb(0x22, 0x22, 0x22);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);

    visuals.widgets.noninteractive.bg_fill = BG_WIDGET;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = BG_WIDGET;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = BG_HOVER;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    ctx.set_style(style);
}
