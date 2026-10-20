fn main() -> eframe::Result {
    let mut options = eframe::NativeOptions::default();
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_title("TableX")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1100.0, 680.0]);
    // Traffic lights sit in the toolbar. The menu itself is the system menu bar.
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false);
    options.viewport = viewport;
    eframe::run_native(
        "TableX",
        options,
        Box::new(|cc| Ok(Box::new(tablex_ui::TableXApp::new(cc)))),
    )
}
