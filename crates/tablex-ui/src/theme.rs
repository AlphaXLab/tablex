use eframe::egui;
use tablex_core::{EngineKind, ThemePreference};

pub fn apply(ctx: &egui::Context, theme: ThemePreference) {
    let visuals = match theme {
        ThemePreference::Dark => dark_visuals(),
        ThemePreference::Light => light_visuals(),
    };
    ctx.set_visuals(visuals);
}

pub fn engine_color(engine: EngineKind, dark: bool) -> egui::Color32 {
    match (engine, dark) {
        (EngineKind::Postgres, true) => hex(0x6cb6ff),
        (EngineKind::Postgres, false) => hex(0x0b57d0),
        (EngineKind::Mysql, true) => hex(0xf0a35e),
        (EngineKind::Mysql, false) => hex(0xb86e00),
        (EngineKind::Sqlite, true) => hex(0x8fce7a),
        (EngineKind::Sqlite, false) => hex(0x1f7a3a),
    }
}

fn dark_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = hex(0x1c1e22);
    visuals.panel_fill = hex(0x181a1e);
    visuals.extreme_bg_color = hex(0x121316);
    visuals.faint_bg_color = hex(0x24262b);
    visuals.code_bg_color = hex(0x121316);
    visuals.selection.bg_fill = hex(0x1d4e89);
    visuals.hyperlink_color = hex(0x6cb6ff);
    visuals.error_fg_color = hex(0xff8b8b);
    visuals.warn_fg_color = hex(0xe6c07b);
    visuals.widgets.noninteractive.bg_fill = hex(0x24262b);
    visuals.widgets.inactive.bg_fill = hex(0x2a2d33);
    visuals.widgets.hovered.bg_fill = hex(0x343841);
    visuals.widgets.active.bg_fill = hex(0x1d4e89);
    visuals.widgets.open.bg_fill = hex(0x2f343c);
    visuals
}

fn light_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::light();
    visuals.window_fill = hex(0xf7f8fa);
    visuals.panel_fill = hex(0xf0f2f5);
    visuals.extreme_bg_color = hex(0xffffff);
    visuals.faint_bg_color = hex(0xe6e9ef);
    visuals.code_bg_color = hex(0xf4f6f8);
    visuals.selection.bg_fill = hex(0xc5ddf6);
    visuals.hyperlink_color = hex(0x0b57d0);
    visuals.error_fg_color = hex(0xb42318);
    visuals.warn_fg_color = hex(0x8a5a00);
    visuals.widgets.noninteractive.bg_fill = hex(0xe8ebf0);
    visuals.widgets.inactive.bg_fill = hex(0xe4e7ee);
    visuals.widgets.hovered.bg_fill = hex(0xd7dce6);
    visuals.widgets.active.bg_fill = hex(0xc5ddf6);
    visuals.widgets.open.bg_fill = hex(0xdce3ee);
    visuals
}

pub fn hex(rgb: u32) -> egui::Color32 {
    egui::Color32::from_rgb(
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
    )
}
