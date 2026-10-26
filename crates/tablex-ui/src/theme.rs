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

pub const ROW_H: f32 = 28.0;
pub const HEADER_H: f32 = 28.0;

/// TablePlus toolbar on Windows and Linux. macOS uses [`TOOLBAR_H_MACOS`]
/// because the traffic lights share that row.
pub const TOOLBAR_H: f32 = 44.0;
/// Unified title-bar row on macOS (traffic lights vertically centered in it).
pub const TOOLBAR_H_MACOS: f32 = 52.0;
/// Hit target for toolbar glyphs (~28×28).
pub const TOOLBAR_ICON: f32 = 28.0;
/// Lucide optical size inside the hit target (16–18 pt).
pub const TOOLBAR_GLYPH: f32 = 17.0;
/// Space between hit targets inside a group. Pitch is [`TOOLBAR_ICON`] + this (~36 pt).
pub const TOOLBAR_ICON_GAP: f32 = 8.0;
/// Extra space, on top of [`TOOLBAR_ICON_GAP`], between logical groups.
pub const TOOLBAR_GROUP_EXTRA: f32 = 10.0;
/// Gap from the 17 pt database glyph box to the dim "SQL" label.
///
/// The database stroke ends about 1.5 pt inside that box, so the visible ink
/// gap is this plus that inset — at least 8 pt, still tighter than a group gap.
pub const TOOLBAR_SQL_GAP: f32 = 8.0;
/// Air between the SQL label / the first right icon and the connection pill.
pub const TOOLBAR_PILL_GAP: f32 = 20.0;
pub const TOOLBAR_PILL_H: f32 = 26.0;
/// Floor for the connection pill. The pill gives up width before icon pitch changes.
pub const TOOLBAR_PILL_MIN: f32 = 36.0;
/// Left frame pad. Plug ink starts ~9 pt into the 28 pt target, so this puts
/// the first ink ~20 pt from the window edge (after the traffic lights on macOS).
pub const TOOLBAR_EDGE_PAD: f32 = 11.0;
/// Right frame pad. The last panel icon's ink ends ~7 pt inside its target,
/// so this puts that ink ~20 pt from the window edge.
pub const TOOLBAR_EDGE_PAD_RIGHT: f32 = 13.0;
/// macOS traffic-light cluster width when lights sit in the toolbar row.
pub const TOOLBAR_TRAFFIC_LIGHTS: f32 = 78.0;
/// Left margin for centering traffic lights (close button from window edge).
pub const TOOLBAR_TRAFFIC_LEFT: f32 = 14.0;

/// Outer toolbar height. 52 pt on macOS, 40 pt everywhere else.
pub fn toolbar_height() -> f32 {
    if cfg!(target_os = "macos") {
        TOOLBAR_H_MACOS
    } else {
        TOOLBAR_H
    }
}

/// Vertical frame padding that centers the 28 pt hit targets in [`toolbar_height`].
///
/// The 26 pt pill is centered inside that same row, so it stays visually centered
/// without the icons overflowing a pill-height content box.
pub fn toolbar_vert_pad() -> f32 {
    (toolbar_height() - TOOLBAR_ICON) / 2.0
}

/// `Ui::add_space` before the "SQL" label when `item_spacing.x` is [`TOOLBAR_ICON_GAP`].
///
/// The 17 pt glyph is centered in the 28 pt hit target. This cancels that inset
/// and the item spacing so the label sits [`TOOLBAR_SQL_GAP`] past the glyph box.
pub fn toolbar_sql_leading() -> f32 {
    TOOLBAR_SQL_GAP - (TOOLBAR_ICON - TOOLBAR_GLYPH) * 0.5 - TOOLBAR_ICON_GAP
}

/// `Ui::add_space` that, together with item spacing, yields [`TOOLBAR_PILL_GAP`].
pub fn toolbar_pill_leading() -> f32 {
    TOOLBAR_PILL_GAP - TOOLBAR_ICON_GAP
}

/// Width of everything placed after the connection pill.
///
/// That is the right-hand pill gap, seven 28 pt targets, the six gaps inside
/// those groups, and two extra group gaps (chart/refresh/search, then ⋮, then
/// the panel toggles).
pub fn toolbar_right_cluster_width() -> f32 {
    let gap = TOOLBAR_ICON_GAP;
    gap + toolbar_pill_leading() + 7.0 * TOOLBAR_ICON + 6.0 * gap + 2.0 * TOOLBAR_GROUP_EXTRA
}

/// Visible gap from the database stroke to the "SQL" label rect.
///
/// Ellipse right edge is viewBox x=21 and the stroke is 2, so the ink ends at
/// x=22 of the 24-wide box.
#[cfg(test)]
pub fn toolbar_sql_ink_gap() -> f32 {
    let ink_right = 21.0 + 1.0;
    let inset = (24.0 - ink_right) * (TOOLBAR_GLYPH / 24.0);
    TOOLBAR_SQL_GAP + inset
}

/// Frame around the toolbar. Left and right differ so both end icons' ink
/// lands ~20 pt from the window edge.
pub fn toolbar_margin() -> Margin {
    Margin {
        left: TOOLBAR_EDGE_PAD as i8,
        right: TOOLBAR_EDGE_PAD_RIGHT as i8,
        top: toolbar_vert_pad() as i8,
        bottom: toolbar_vert_pad() as i8,
    }
}

#[cfg(test)]
mod toolbar_layout_tests {
    use super::*;
    use eframe::egui;

    #[test]
    fn toolbar_matches_tableplus_chrome() {
        assert!((42.0..46.0).contains(&TOOLBAR_H));
        assert!((50.0..54.0).contains(&TOOLBAR_H_MACOS));
        assert!((24.0..27.0).contains(&TOOLBAR_PILL_H));
        assert!((16.0..18.5).contains(&TOOLBAR_GLYPH));
        assert!((27.0..29.0).contains(&TOOLBAR_ICON));
        assert!((10.0..14.0).contains(&TOOLBAR_EDGE_PAD));
        assert!((12.0..16.0).contains(&TOOLBAR_EDGE_PAD_RIGHT));
        assert!((20.0..28.0).contains(&TOOLBAR_PILL_GAP));
        assert!((0.0..48.0).contains(&TOOLBAR_PILL_MIN));
        let pitch = TOOLBAR_ICON + TOOLBAR_ICON_GAP;
        assert!((34.0..=38.0).contains(&pitch), "pitch {pitch}");
        assert!((6.0..10.0).contains(&TOOLBAR_ICON_GAP));
        assert!((8.0..14.0).contains(&TOOLBAR_GROUP_EXTRA));
        assert!((6.0..=12.0).contains(&TOOLBAR_SQL_GAP));
        let from_glyph =
            (TOOLBAR_ICON - TOOLBAR_GLYPH) * 0.5 + TOOLBAR_ICON_GAP + toolbar_sql_leading();
        assert!(
            (from_glyph - TOOLBAR_SQL_GAP).abs() < 0.1,
            "sql gap from glyph {from_glyph}"
        );
        assert!(
            toolbar_sql_ink_gap() >= 8.0,
            "SQL ink gap {}",
            toolbar_sql_ink_gap()
        );
        assert!((toolbar_pill_leading() + TOOLBAR_ICON_GAP - TOOLBAR_PILL_GAP).abs() < 0.1);
        for height in [TOOLBAR_H, TOOLBAR_H_MACOS] {
            let pad = (height - TOOLBAR_ICON) / 2.0;
            assert!((pad * 2.0 + TOOLBAR_ICON - height).abs() < 0.5);
            assert!(height - pad * 2.0 + 0.5 >= TOOLBAR_PILL_H);
        }
        let live = if cfg!(target_os = "macos") {
            TOOLBAR_H_MACOS
        } else {
            TOOLBAR_H
        };
        assert!((toolbar_height() - live).abs() < 0.1);
        assert!((toolbar_vert_pad() * 2.0 + TOOLBAR_ICON - live).abs() < 0.5);
        assert!((70.0..80.0).contains(&TOOLBAR_TRAFFIC_LIGHTS));
        let margin = toolbar_margin();
        assert_eq!(margin.left, TOOLBAR_EDGE_PAD as i8);
        assert_eq!(margin.right, TOOLBAR_EDGE_PAD_RIGHT as i8);
    }

    /// The label used to sit on the database icon (negative item gap, PRs #8/#18).
    #[test]
    fn sql_label_sits_eight_points_from_the_glyph() {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 80.0),
            )),
            ..Default::default()
        };
        let mut gap = None;
        let output = ctx.run_ui(input, |ui| {
            ui.spacing_mut().item_spacing.x = TOOLBAR_ICON_GAP;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = TOOLBAR_ICON_GAP;
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(TOOLBAR_ICON, TOOLBAR_ICON),
                    egui::Sense::hover(),
                );
                ui.add_space(toolbar_sql_leading());
                let label = ui.label(egui::RichText::new("SQL").size(12.0));
                let glyph_right = rect.center().x + TOOLBAR_GLYPH * 0.5;
                gap = Some(label.rect.left() - glyph_right);
            });
        });
        output.drop_without_applying_deltas();
        let gap = gap.expect("toolbar row laid out");
        assert!(
            (gap - TOOLBAR_SQL_GAP).abs() < 1.5,
            "SQL should sit ~{TOOLBAR_SQL_GAP} pt from the glyph, got {gap}"
        );
    }

    /// Same spacing sequence as the workspace toolbar, without the app state.
    #[test]
    fn toolbar_groups_are_wider_than_the_icon_pitch() {
        let ctx = egui::Context::default();
        let width = 1280.0;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 80.0),
            )),
            ..Default::default()
        };
        let mut recorded = None;
        let output = ctx.run_ui(input, |ui| {
            ui.spacing_mut().item_spacing.x = TOOLBAR_ICON_GAP;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = TOOLBAR_ICON_GAP;
                let content_right = ui.max_rect().right();
                let icon = |ui: &mut egui::Ui| {
                    ui.allocate_exact_size(
                        egui::vec2(TOOLBAR_ICON, TOOLBAR_ICON),
                        egui::Sense::hover(),
                    )
                    .0
                };
                let plug = icon(ui);
                let disc = icon(ui);
                ui.add_space(TOOLBAR_GROUP_EXTRA);
                let eye = icon(ui);
                let list = icon(ui);
                ui.add_space(TOOLBAR_GROUP_EXTRA);
                let lock = icon(ui);
                ui.add_space(TOOLBAR_GROUP_EXTRA);
                let db = icon(ui);
                ui.add_space(toolbar_sql_leading());
                let sql = ui.label(egui::RichText::new("SQL").size(12.0));
                ui.add_space(toolbar_pill_leading());
                let right_w = toolbar_right_cluster_width();
                let pill_w = (ui.available_width() - right_w).max(TOOLBAR_PILL_MIN);
                let (pill, _) = ui
                    .allocate_exact_size(egui::vec2(pill_w, TOOLBAR_PILL_H), egui::Sense::hover());
                ui.add_space(toolbar_pill_leading());
                let chart = icon(ui);
                let refresh = icon(ui);
                let search = icon(ui);
                ui.add_space(TOOLBAR_GROUP_EXTRA);
                let more = icon(ui);
                ui.add_space(TOOLBAR_GROUP_EXTRA);
                let _side = icon(ui);
                let _bottom = icon(ui);
                let side_r = icon(ui);
                recorded = Some((
                    plug,
                    disc,
                    eye,
                    list,
                    lock,
                    db,
                    sql.rect,
                    pill,
                    chart,
                    refresh,
                    search,
                    more,
                    side_r,
                    content_right,
                ));
            });
        });
        output.drop_without_applying_deltas();
        let (
            plug,
            disc,
            eye,
            list,
            lock,
            db,
            sql,
            pill,
            chart,
            refresh,
            search,
            more,
            side_r,
            right,
        ) = recorded.expect("row");

        let pitch = TOOLBAR_ICON + TOOLBAR_ICON_GAP;
        let group = TOOLBAR_ICON_GAP + TOOLBAR_GROUP_EXTRA;
        let near = |value: f32, expected: f32, what: &str| {
            assert!(
                (value - expected).abs() < 1.0,
                "{what}: {value} vs {expected}"
            );
        };
        near(disc.left() - plug.left(), pitch, "plug pitch");
        near(eye.left() - disc.right(), group, "disconnect|eye");
        near(list.left() - eye.left(), pitch, "eye pitch");
        near(lock.left() - list.right(), group, "list|lock");
        near(db.left() - lock.right(), group, "lock|db");
        let glyph_right = db.center().x + TOOLBAR_GLYPH * 0.5;
        near(sql.left() - glyph_right, TOOLBAR_SQL_GAP, "sql glyph gap");
        near(pill.left() - sql.right(), TOOLBAR_PILL_GAP, "sql|pill");
        near(chart.left() - pill.right(), TOOLBAR_PILL_GAP, "pill|chart");
        near(refresh.left() - chart.left(), pitch, "chart pitch");
        near(search.left() - refresh.left(), pitch, "refresh pitch");
        near(more.left() - search.right(), group, "search|more");
        near(side_r.right() - right, 0.0, "last icon vs content edge");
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
