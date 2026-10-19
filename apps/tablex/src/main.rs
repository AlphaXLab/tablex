fn main() -> eframe::Result {
    let mut options = eframe::NativeOptions::default();
    options.viewport = eframe::egui::ViewportBuilder::default()
        .with_title("TableX")
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([880.0, 560.0]);
    eframe::run_native(
        "TableX",
        options,
        Box::new(|cc| Ok(Box::new(tablex_ui::TableXApp::new(cc)))),
    )
}
