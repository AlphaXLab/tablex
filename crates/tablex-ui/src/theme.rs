use eframe::egui;
use tablex_core::EngineKind;

pub const ERROR: egui::Color32 = egui::Color32::from_rgb(255, 139, 139);

pub fn apply(ctx: &egui::Context) {
    ctx.set_visuals(dark_visuals());
}

pub fn engine_color(engine: EngineKind) -> egui::Color32 {
    match engine {
        EngineKind::Postgres => hex(0x6cb6ff),
        EngineKind::Mysql => hex(0xf0a35e),
        EngineKind::Sqlite => hex(0x8fce7a),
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
    visuals.error_fg_color = ERROR;
    visuals.warn_fg_color = hex(0xe6c07b);
    visuals.widgets.noninteractive.bg_fill = hex(0x24262b);
    visuals.widgets.inactive.bg_fill = hex(0x2a2d33);
    visuals.widgets.hovered.bg_fill = hex(0x343841);
    visuals.widgets.active.bg_fill = hex(0x1d4e89);
    visuals.widgets.open.bg_fill = hex(0x2f343c);
    visuals
}

pub fn hex(rgb: u32) -> egui::Color32 {
    egui::Color32::from_rgb(
        ((rgb >> 16) & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        (rgb & 0xff) as u8,
    )
}
