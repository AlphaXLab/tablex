fn main() -> eframe::Result {
    // macOS menu bar / Dock name: binary is `tablex`, display name must be TableX.
    #[cfg(target_os = "macos")]
    macos::set_process_name("TableX");

    let mut options = eframe::NativeOptions::default();
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_title("TableX")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1100.0, 680.0]);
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
