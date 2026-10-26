fn main() -> eframe::Result {
    // macOS menu bar / Dock name helpers. The bold app-menu title still comes from
    // CFBundleName (TableX.app) or the executable name (bare `tablex` → "tablex").
    #[cfg(target_os = "macos")]
    macos::set_process_name("TableX");

    let icon = load_app_icon();

    let mut options = eframe::NativeOptions::default();
    let mut initial = [1440.0_f32, 900.0];
    if std::env::var_os("TABLEX_E2E").is_some() {
        if let Ok(spec) = std::env::var("TABLEX_E2E_SIZE") {
            if let Some((width, height)) = spec.split_once('x').or_else(|| spec.split_once('X')) {
                if let (Ok(width), Ok(height)) =
                    (width.trim().parse::<f32>(), height.trim().parse::<f32>())
                {
                    if width >= 200.0 && height >= 200.0 {
                        initial = [width, height];
                    }
                }
            }
        }
    }
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("TableX")
        .with_inner_size(initial)
        .with_min_inner_size([1100.0, 680.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    // Unified title bar: content draws edge-to-edge; traffic lights sit in our
    // toolbar (52pt on macOS, 44pt elsewhere). egui-winit maps
    // titlebar_shown(false) → titlebarAppearsTransparent.
    // On macOS 26 Tahoe that flag alone is not enough — see macos::enforce_unified_chrome.
    #[cfg(target_os = "macos")]
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
        .with_titlebar_buttons_shown(true);
    options.viewport = viewport;
    // Headless runs (Xvfb) cannot create a wgpu surface. Production stays on wgpu.
    if std::env::var_os("TABLEX_E2E").is_some() {
        options.renderer = eframe::Renderer::Glow;
    }
    eframe::run_native(
        "TableX",
        options,
        Box::new(|cc| Ok(Box::new(HostedApp::new(cc)))),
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

/// Thin host so we can re-apply AppKit chrome after each egui frame on macOS.
/// `tablex-ui` forbids `unsafe`, so the objc2 title-bar fix lives here.
struct HostedApp {
    inner: tablex_ui::TableXApp,
}

impl HostedApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            inner: tablex_ui::TableXApp::new(cc),
        }
    }
}

impl eframe::App for HostedApp {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
        #[cfg(target_os = "macos")]
        {
            let ctx = ui.ctx().clone();
            let inset = macos::fullscreen_top_inset(frame) / ctx.zoom_factor();
            let id = eframe::egui::Id::unique(macos::FULLSCREEN_TOP_INSET_ID);
            let prev: f32 = ctx.data(|d| d.get_temp(id)).unwrap_or(0.0);
            ctx.data_mut(|d| d.insert_temp(id, inset));
            if (inset - prev).abs() > 0.1 && std::env::var_os("TABLEX_DEBUG_CHROME").is_some() {
                eprintln!("fullscreen top inset {prev:.1} -> {inset:.1} pt");
            }
            let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            if (inset - prev).abs() > 0.1 || inset > 0.0 {
                // Title bar is sliding or shown: follow it smoothly.
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            } else if fullscreen {
                // Menu-bar reveal doesn't send us input events; poll for it.
                ctx.request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        self.inner.ui(ui, frame);
        #[cfg(target_os = "macos")]
        macos::enforce_unified_chrome(frame);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.inner.save(storage);
    }

    fn auto_save_interval(&self) -> std::time::Duration {
        self.inner.auto_save_interval()
    }

    fn clear_color(&self, visuals: &eframe::egui::Visuals) -> [f32; 4] {
        self.inner.clear_color(visuals)
    }

    fn persist_egui_memory(&self) -> bool {
        self.inner.persist_egui_memory()
    }
}

#[cfg(target_os = "macos")]
mod macos;
