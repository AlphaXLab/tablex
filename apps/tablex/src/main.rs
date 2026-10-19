fn main() -> eframe::Result {
    let mut options = eframe::NativeOptions::default();
    options.viewport = eframe::egui::ViewportBuilder::default()
        .with_title("TableX")
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([1100.0, 680.0]);
    eframe::run_native(
        "TableX",
        options,
        Box::new(|cc| Ok(Box::new(tablex_ui::TableXApp::new(cc)))),
    )
}
