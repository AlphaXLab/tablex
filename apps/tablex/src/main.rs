fn main() -> eframe::Result {
    // macOS menu bar / Dock name: binary is `tablex`, display name must be TableX.
    #[cfg(target_os = "macos")]
    macos::set_process_name("TableX");

    let icon = load_app_icon();

    let mut options = eframe::NativeOptions::default();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("TableX")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1100.0, 680.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    // Traffic lights sit IN the toolbar row (unified title bar). Win/Linux keep
    // normal window decorations.
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false) // transparent titlebar → content draws behind lights
        .with_title_shown(false)
        .with_titlebar_buttons_shown(true);
    options.viewport = viewport;
    eframe::run_native(
        "TableX",
        options,
        Box::new(|cc| Ok(Box::new(tablex_ui::TableXApp::new(cc)))),
    )
}

/// Prefer 512 for Dock / taskbar sharpness; fall back to 256.
fn load_app_icon() -> Option<eframe::egui::IconData> {
    const PNG_512: &[u8] = include_bytes!("../../../assets/icons/tablex-512.png");
    const PNG_256: &[u8] = include_bytes!("../../../assets/icons/tablex-256.png");
    eframe::icon_data::from_png_bytes(PNG_512)
        .or_else(|_| eframe::icon_data::from_png_bytes(PNG_256))
        .map_err(|err| eprintln!("tablex: could not load app icon: {err}"))
        .ok()
}

/// Set `NSProcessInfo` process name so the app menu reads "TableX" under `cargo run`.
#[cfg(target_os = "macos")]
mod macos {
    use objc2_foundation::{NSProcessInfo, NSString};

    pub fn set_process_name(name: &str) {
        // AppKit entry point so the menu bar shows "TableX" under `cargo run`.
        let info = NSProcessInfo::processInfo();
        let name = NSString::from_str(name);
        info.setProcessName(&name);
    }
}
