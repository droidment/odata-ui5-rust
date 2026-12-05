use egui::{Color32, CornerRadius, Stroke, Visuals};

/// SAP Fiori Horizon palette tokens for Morning (Light) and Evening (Dark).
pub struct HorizonPalette {
    pub shell_bg: Color32,
    pub shell_fg: Color32,
    pub page_bg: Color32,
    pub card_bg: Color32,
    pub card_border: Color32,
    pub accent: Color32,
    pub muted_text: Color32,
    pub positive_fg: Color32,
    pub positive_bg: Color32,
    pub warning_fg: Color32,
    pub warning_bg: Color32,
    pub negative_fg: Color32,
    pub negative_bg: Color32,
    pub neutral_fg: Color32,
    pub neutral_bg: Color32,
}

pub fn palette(dark_mode: bool) -> HorizonPalette {
    if dark_mode {
        HorizonPalette {
            shell_bg: Color32::from_rgb(20, 26, 33),
            shell_fg: Color32::from_rgb(236, 241, 247),
            page_bg: Color32::from_rgb(18, 23, 28),
            card_bg: Color32::from_rgb(28, 35, 43),
            card_border: Color32::from_rgb(56, 68, 82),
            accent: Color32::from_rgb(77, 177, 255),
            muted_text: Color32::from_rgb(163, 177, 194),
            positive_fg: Color32::from_rgb(112, 235, 160),
            positive_bg: Color32::from_rgb(24, 62, 42),
            warning_fg: Color32::from_rgb(255, 203, 102),
            warning_bg: Color32::from_rgb(74, 53, 16),
            negative_fg: Color32::from_rgb(255, 140, 140),
            negative_bg: Color32::from_rgb(76, 24, 28),
            neutral_fg: Color32::from_rgb(185, 198, 212),
            neutral_bg: Color32::from_rgb(44, 52, 62),
        }
    } else {
        HorizonPalette {
            shell_bg: Color32::from_rgb(255, 255, 255),
            shell_fg: Color32::from_rgb(29, 45, 62),
            page_bg: Color32::from_rgb(245, 246, 247),
            card_bg: Color32::from_rgb(255, 255, 255),
            card_border: Color32::from_rgb(217, 224, 230),
            accent: Color32::from_rgb(0, 112, 242),
            muted_text: Color32::from_rgb(91, 115, 139),
            positive_fg: Color32::from_rgb(28, 124, 64),
            positive_bg: Color32::from_rgb(230, 247, 236),
            warning_fg: Color32::from_rgb(179, 98, 0),
            warning_bg: Color32::from_rgb(255, 243, 224),
            negative_fg: Color32::from_rgb(187, 0, 0),
            negative_bg: Color32::from_rgb(253, 234, 234),
            neutral_fg: Color32::from_rgb(71, 91, 112),
            neutral_bg: Color32::from_rgb(234, 238, 242),
        }
    }
}

pub fn horizon_light_visuals() -> Visuals {
    let p = palette(false);
    let mut visuals = Visuals::light();
    visuals.panel_fill = p.page_bg;
    visuals.window_fill = p.card_bg;
    visuals.faint_bg_color = Color32::from_rgb(249, 250, 251);
    visuals.extreme_bg_color = Color32::from_rgb(255, 255, 255);
    visuals.window_stroke = Stroke::new(1.0, p.card_border);
    visuals.selection.bg_fill = Color32::from_rgb(225, 239, 255);
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.card_border);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(240, 243, 247);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(198, 208, 218));
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    visuals
}

pub fn horizon_dark_visuals() -> Visuals {
    let p = palette(true);
    let mut visuals = Visuals::dark();
    visuals.panel_fill = p.page_bg;
    visuals.window_fill = p.card_bg;
    visuals.faint_bg_color = Color32::from_rgb(33, 41, 50);
    visuals.extreme_bg_color = Color32::from_rgb(16, 20, 25);
    visuals.window_stroke = Stroke::new(1.0, p.card_border);
    visuals.selection.bg_fill = Color32::from_rgb(24, 62, 102);
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);
    visuals
}

/// Maps SAP Fiori OData `UI.Criticality` (`1` = Negative, `2` = Warning, `3` = Positive, `0/else` = Neutral)
/// to foreground and background badge colors.
pub fn criticality_colors(criticality: Option<i64>, dark_mode: bool) -> (Color32, Color32) {
    let p = palette(dark_mode);
    match criticality {
        Some(3) => (p.positive_fg, p.positive_bg),
        Some(2) => (p.warning_fg, p.warning_bg),
        Some(1) => (p.negative_fg, p.negative_bg),
        _ => (p.neutral_fg, p.neutral_bg),
    }
}
