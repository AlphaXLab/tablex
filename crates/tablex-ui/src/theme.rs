//! Dark and light palettes, type scale, spacing, and bundled fonts.
//!
//! Inter (UI) and JetBrains Mono (SQL and data) are shipped under the SIL Open
//! Font License. The license texts live next to the files in `assets/fonts/`.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontFamily, FontId, Frame, Margin, Shadow, Stroke,
};
use tablex_core::{EngineKind, ThemePreference};

pub const SPACE_1: f32 = 4.0;
pub const SPACE_2: f32 = 8.0;
pub const SPACE_3: f32 = 12.0;
pub const SPACE_4: f32 = 16.0;
pub const SPACE_5: f32 = 24.0;

pub const RADIUS_SM: u8 = 4;
pub const RADIUS_MD: u8 = 8;
pub const RADIUS_LG: u8 = 10;
pub const RADIUS_PILL: u8 = 12;

pub const ROW_H: f32 = 28.0;
pub const HEADER_H: f32 = 28.0;

/// TablePlus-matched toolbar chrome: ~40 pt tall, pill ~26 pt, icons ~17 pt.
pub const TOOLBAR_H: f32 = 40.0;
/// Hit target for toolbar glyphs (~28×28).
pub const TOOLBAR_ICON: f32 = 28.0;
/// Lucide optical size inside the hit target (16–18 pt).
pub const TOOLBAR_GLYPH: f32 = 17.0;
/// Item spacing so center-to-center pitch is ~24 pt (TablePlus).
pub const TOOLBAR_ICON_GAP: f32 = -4.0;
/// Clear air between the icon clusters and the connection pill.
pub const TOOLBAR_PILL_GAP: f32 = 20.0;
pub const TOOLBAR_PILL_H: f32 = 26.0;
/// Horizontal padding inside the toolbar frame (window edges / after lights).
pub const TOOLBAR_EDGE_PAD: f32 = 14.0;
/// Vertical padding so the pill is centered in [`TOOLBAR_H`].
pub const TOOLBAR_VERT_PAD: f32 = (TOOLBAR_H - TOOLBAR_PILL_H) / 2.0;
/// macOS traffic-light cluster width when lights sit in the toolbar row.
pub const TOOLBAR_TRAFFIC_LIGHTS: f32 = 78.0;
/// Left margin for centering traffic lights (close button from window edge).
pub const TOOLBAR_TRAFFIC_LEFT: f32 = 14.0;

#[cfg(test)]
mod toolbar_layout_tests {
    use super::*;

    #[test]
    fn toolbar_matches_tableplus_chrome() {
        assert!((38.0..41.0).contains(&TOOLBAR_H));
        assert!((24.0..27.0).contains(&TOOLBAR_PILL_H));
        assert!((16.0..18.5).contains(&TOOLBAR_GLYPH));
        assert!((27.0..29.0).contains(&TOOLBAR_ICON));
        assert!((12.0..16.5).contains(&TOOLBAR_EDGE_PAD));
        assert!((16.0..24.5).contains(&TOOLBAR_PILL_GAP));
        // Pitch ≈ 24 pt with 28 pt hit targets → slightly negative item spacing.
        assert!((TOOLBAR_ICON + TOOLBAR_ICON_GAP - 24.0).abs() < 0.5);
        assert!((TOOLBAR_VERT_PAD * 2.0 + TOOLBAR_PILL_H - TOOLBAR_H).abs() < 0.5);
        assert!((70.0..80.0).contains(&TOOLBAR_TRAFFIC_LIGHTS));
    }
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        "InterSemi".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-SemiBold.ttf"
        ))),
    );
    fonts.font_data.insert(
        "JetBrainsMono".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/JetBrainsMono-Regular.ttf"
        ))),
    );

    fonts
        .families
        .get_mut(&FontFamily::Proportional)
        .unwrap()
        .insert(0, "Inter".to_owned());
    fonts
        .families
        .get_mut(&FontFamily::Monospace)
        .unwrap()
        .insert(0, "JetBrainsMono".to_owned());
    fonts.families.insert(
        FontFamily::Name("InterSemi".into()),
        vec!["InterSemi".to_owned(), "Inter".to_owned()],
    );
    ctx.set_fonts(fonts);
}

pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("InterSemi".into()))
}

pub fn ui(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

pub fn apply(ctx: &egui::Context, theme: ThemePreference) {
    let dark = matches!(theme, ThemePreference::Dark);
    ctx.set_visuals(visuals(dark));
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(SPACE_2, SPACE_1);
        style.spacing.button_padding = egui::vec2(10.0, 5.0);
        style.spacing.interact_size = egui::vec2(28.0, 20.0);
        style.spacing.menu_margin = Margin::same(6);
        style.spacing.window_margin = Margin::same(12);
        style.spacing.indent = 14.0;
        style.text_styles.insert(egui::TextStyle::Small, ui(11.0));
        style.text_styles.insert(egui::TextStyle::Body, ui(13.0));
        style.text_styles.insert(egui::TextStyle::Button, ui(13.0));
        style
            .text_styles
            .insert(egui::TextStyle::Heading, semi(18.0));
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, mono(13.0));
    });
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub canvas: Color32,
    pub sidebar: Color32,
    pub chrome: Color32,
    pub elevated: Color32,
    pub button: Color32,
    pub input: Color32,
    pub hover: Color32,
    pub selection: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    pub text_faint: Color32,
    pub separator: Color32,
    pub accent: Color32,
    pub production: Color32,
    pub production_bg: Color32,
    pub production_text: Color32,
    pub header: Color32,
    pub zebra: Color32,
    pub grid_line: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub ok: Color32,
    pub ok_bg: Color32,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            canvas: hex(0x1b1c20),
            sidebar: hex(0x23252b),
            chrome: hex(0x202228),
            elevated: hex(0x2c2f36),
            button: hex(0x2a2d34),
            input: hex(0x16171b),
            hover: hex(0x31343c),
            selection: hex(0x24344c),
            text: hex(0xe7e8ec),
            text_muted: hex(0x9aa0ab),
            text_faint: hex(0x6e7582),
            separator: hex(0x343740),
            accent: hex(0x4c8dff),
            production: hex(0xe24b4b),
            production_bg: hex(0x3a2224),
            production_text: hex(0xffb4b4),
            header: hex(0x25272d),
            zebra: hex(0x202228),
            // Visible through header / zebra / selection, still a hairline.
            grid_line: hex(0x3a3f4a),
            danger: hex(0xff8b8b),
            danger_bg: hex(0x481c1c),
            ok: hex(0x3dd68c),
            ok_bg: hex(0x1c3a2c),
        }
    } else {
        Palette {
            canvas: hex(0xffffff),
            sidebar: hex(0xf3f4f6),
            chrome: hex(0xf7f8fa),
            elevated: hex(0xffffff),
            button: hex(0xe8eaee),
            input: hex(0xf4f5f7),
            hover: hex(0xe4e7ee),
            selection: hex(0xd7e4f8),
            text: hex(0x1c1d21),
            text_muted: hex(0x5c6573),
            text_faint: hex(0x8b93a1),
            separator: hex(0xe1e3e8),
            accent: hex(0x1d5fd1),
            production: hex(0xd1242f),
            production_bg: hex(0xfde8e8),
            production_text: hex(0x9f1239),
            header: hex(0xe4e7ee),
            zebra: hex(0xf3f5f8),
            grid_line: hex(0xc5cad4),
            danger: hex(0xb42318),
            danger_bg: hex(0xfde8e8),
            ok: hex(0x0e7a43),
            ok_bg: hex(0xe3f6eb),
        }
    }
}

/// RGB for a status-color swatch (independent of light/dark for the picker dots).
pub fn status_swatch(color: tablex_core::StatusColor) -> Color32 {
    use tablex_core::StatusColor;
    match color {
        StatusColor::Default => hex(0x4c8dff),
        StatusColor::Grey => hex(0x8b93a1),
        StatusColor::Blue => hex(0x3b82f6),
        StatusColor::Gold => hex(0xeab308),
        StatusColor::Green => hex(0x22c55e),
        StatusColor::Red => hex(0xef4444),
    }
}

/// Fill used for the toolbar connection pill from the connection's tag.
pub fn tag_pill_colors(environment: tablex_core::Environment, dark: bool) -> (Color32, Color32) {
    use tablex_core::Environment;
    let pal = palette(dark);
    match environment {
        Environment::Production => (pal.production_bg, pal.production_text),
        Environment::Staging => {
            if dark {
                (hex(0x3a3218), hex(0xf0d78c))
            } else {
                (hex(0xfef3c7), hex(0x92400e))
            }
        }
        Environment::Development => {
            if dark {
                (hex(0x1c3a2c), hex(0x86efac))
            } else {
                (hex(0xdcfce7), hex(0x166534))
            }
        }
        Environment::Local => (pal.elevated, pal.text),
    }
}

pub fn engine_fill(engine: EngineKind) -> Color32 {
    match engine {
        EngineKind::Postgres => hex(0x2f6fed),
        EngineKind::Mysql => hex(0xe07a1f),
        EngineKind::Sqlite => hex(0x0f8f86),
        EngineKind::SqlServer => hex(0xc43d3d),
        EngineKind::Redis => hex(0xd82c20),
    }
}

pub fn environment_color(environment: tablex_core::Environment, dark: bool) -> Color32 {
    use tablex_core::Environment;
    match (environment, dark) {
        (Environment::Local, true) => hex(0x9aa3b5),
        (Environment::Local, false) => hex(0x5c6578),
        (Environment::Development, true) => hex(0x3dd68c),
        (Environment::Development, false) => hex(0x0e7a43),
        (Environment::Staging, true) => hex(0xf0b429),
        (Environment::Staging, false) => hex(0x9a6700),
        (Environment::Production, true) => hex(0xff5d5d),
        (Environment::Production, false) => hex(0xd1242f),
    }
}

fn visuals(dark: bool) -> egui::Visuals {
    let pal = palette(dark);
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.window_fill = pal.chrome;
    visuals.panel_fill = pal.sidebar;
    visuals.extreme_bg_color = pal.input;
    visuals.faint_bg_color = pal.elevated;
    visuals.code_bg_color = pal.input;
    visuals.selection.bg_fill = pal.selection;
    visuals.hyperlink_color = pal.accent;
    visuals.error_fg_color = pal.danger;
    visuals.warn_fg_color = if dark { hex(0xe6c07b) } else { hex(0x8a5a00) };
    let text = Stroke::new(1.0, pal.text);
    let hairline = Stroke::new(1.0, pal.separator);
    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.fg_stroke = text;
        widget.bg_stroke = hairline;
        widget.corner_radius = CornerRadius::same(RADIUS_MD);
    }
    visuals.widgets.noninteractive.bg_fill = pal.sidebar;
    visuals.widgets.inactive.bg_fill = pal.button;
    visuals.widgets.hovered.bg_fill = pal.hover;
    visuals.widgets.active.bg_fill = pal.selection;
    visuals.widgets.open.bg_fill = pal.elevated;
    // Window title bars paint with `widgets.open.weak_bg_fill` when topmost.
    // Match `window_fill` so the header is not a separate color band.
    visuals.widgets.open.weak_bg_fill = pal.chrome;
    visuals.widgets.noninteractive.weak_bg_fill = pal.chrome;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text);
    visuals.menu_corner_radius = CornerRadius::same(RADIUS_MD);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_LG);
    visuals.selection.bg_fill = pal.selection;
    visuals.selection.stroke = Stroke::new(1.0, pal.accent);
    visuals.window_stroke = Stroke::new(1.0, pal.separator);
    // Centered soft shadow — a large X offset reads as a duplicate frame edge.
    visuals.window_shadow = Shadow {
        offset: [0, 10],
        blur: 24,
        spread: 0,
        color: if dark {
            Color32::from_black_alpha(120)
        } else {
            Color32::from_black_alpha(40)
        },
    };
    visuals.weak_text_color = Some(pal.text_muted);
    visuals
}

/// Title strip for modal sheets: same fill as the body, no stroke (no divider).
///
/// egui's default title frame reuses the window stroke, which draws a hard line
/// under the centered title. TablePlus sheets are one uniform surface.
pub fn sheet_title_frame(ctx: &egui::Context) -> Frame {
    let style = ctx.style_of(ctx.theme());
    Frame::new()
        .inner_margin(style.spacing.window_margin)
        .corner_radius(style.visuals.window_corner_radius)
        .fill(style.visuals.window_fill)
        .stroke(Stroke::NONE)
}

pub fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb(
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
    )
}
