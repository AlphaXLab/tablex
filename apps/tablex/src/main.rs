fn main() -> eframe::Result {
    // macOS menu bar / Dock name helpers. The bold app-menu title still comes from
    // CFBundleName (TableX.app) or the executable name (bare `tablex` → "tablex").
    #[cfg(target_os = "macos")]
    macos::set_process_name("TableX");

    // Dock / taskbar logo on GNOME & Wayland needs a matching .desktop entry.
    #[cfg(target_os = "linux")]
    linux_desktop::ensure_installed_in_background();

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
    // Wayland app_id / X11 WM_CLASS: must match tablex.desktop (and its
    // StartupWMClass) so the dock shows our icon. eframe's Linux storage dir
    // is lowercased ("~/.local/share/tablex"), so persistence is unchanged.
    #[cfg(target_os = "linux")]
    {
        viewport = viewport.with_app_id(linux_desktop::APP_ID);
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
            // Space changes and the title-bar hide that follows them do not
            // deliver input. Observers wake us; while full screen we sample
            // every frame so a mid-swipe overlap cannot stay reserved.
            macos::install_inset_observers(&ctx);
            let zoom = ctx.zoom_factor();
            let chrome = macos::fullscreen_chrome(frame, zoom);
            let inset = chrome.inset_pt / zoom;
            let inset_id = eframe::egui::Id::unique(macos::FULLSCREEN_TOP_INSET_ID);
            let reveal_id = eframe::egui::Id::unique(macos::FULLSCREEN_REVEAL_ID);
            let defer_id = eframe::egui::Id::unique(macos::TRAFFIC_LIGHTS_DEFER_ID);
            ctx.data_mut(|data| {
                data.insert_temp(inset_id, inset);
                data.insert_temp(reveal_id, chrome.reveal);
                data.insert_temp(defer_id, chrome.defer_windowed_lights);
            });
            let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            if fullscreen || inset > 0.0 || chrome.reveal > 0.0 || macos::inset_burst_active() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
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

mod fullscreen_inset;
#[cfg(target_os = "linux")]
mod linux_desktop;
#[cfg(target_os = "macos")]
mod macos;
