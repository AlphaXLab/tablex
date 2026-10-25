//! macOS AppKit chrome: unified transparent title bar + app-menu name.
//!
//! egui-winit 0.37 maps `titlebar_shown(false)` → winit `with_titlebar_transparent(true)`,
//! which calls `NSWindow.setTitlebarAppearsTransparent(true)` once at window creation
//! together with `NSFullSizeContentViewWindowMask` and `titleVisibility = hidden`.
//!
//! On macOS 26 (Tahoe), AppKit still draws an opaque `NSTitlebarBackgroundView` /
//! glass effect under the traffic lights even when those flags are set. Content then
//! sits under that row and the 40pt toolbar is clipped. Ghostty's Tahoe path clears
//! the titlebar view layer and hides the background view; we do the same via objc2
//! every frame (AppKit resets chrome on resize / fullscreen exit).
//!
//! The bold menu-bar app name comes from `CFBundleName` when running as `TableX.app`,
//! or from the executable basename when running a bare binary. `NSProcessInfo.setProcessName`
//! does **not** change it. We still set the process name and re-title the first main-menu
//! item after muda installs the menu (helps some macOS versions); the reliable path is
//! launching the `.app` (see `scripts/run-mac.sh`).

use eframe::Frame;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSColor, NSTitlebarSeparatorStyle, NSView, NSWindow, NSWindowButton,
    NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{NSProcessInfo, NSString};
use raw_window_handle::{AppKitWindowHandle, HasWindowHandle, RawWindowHandle};

const APP_MENU_TITLE: &str = "TableX";

/// Set `NSProcessInfo` process name early. Does not change the bold menu-bar title on
/// modern macOS; kept for About panels / activity monitor consistency under `cargo run`.
pub fn set_process_name(name: &str) {
    let info = NSProcessInfo::processInfo();
    let name = NSString::from_str(name);
    info.setProcessName(&name);
}

/// Re-apply unified title-bar flags and clear Tahoe's opaque titlebar background.
///
/// Safe to call every frame alongside `Frame::set_traffic_lights_position`.
pub fn enforce_unified_chrome(frame: &Frame) {
    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return;
    };
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(ns_window) = ns_window_from_handle(appkit) else {
        return;
    };

    apply_window_flags(&ns_window);
    clear_titlebar_background(&ns_window);
    force_app_menu_title(mtm);
    let _ = mtm;
}

fn apply_window_flags(ns_window: &NSWindow) {
    if !ns_window.titlebarAppearsTransparent() {
        ns_window.setTitlebarAppearsTransparent(true);
    }
    if ns_window.titleVisibility() != NSWindowTitleVisibility::Hidden {
        ns_window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    }
    ns_window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);

    let mut mask = ns_window.styleMask();
    if !mask.contains(NSWindowStyleMask::FullSizeContentView) {
        mask |= NSWindowStyleMask::FullSizeContentView;
        ns_window.setStyleMask(mask);
    }
}

fn clear_titlebar_background(ns_window: &NSWindow) {
    if ns_window
        .styleMask()
        .contains(NSWindowStyleMask::FullScreen)
    {
        return;
    }

    let Some(close) = ns_window.standardWindowButton(NSWindowButton::CloseButton) else {
        return;
    };

    // Button → NSTitlebarView → NSTitlebarContainerView (same walk as eframe).
    // SAFETY: main thread; views stay retained while we walk superviews.
    let Some(titlebar_view) = (unsafe { close.superview() }) else {
        return;
    };
    let Some(titlebar_container) = (unsafe { titlebar_view.superview() }) else {
        return;
    };

    // macOS 26+ (Tahoe): hide NSTitlebarBackgroundView / glass fills and clear the
    // titlebar layer. Older releases: hide the NSVisualEffectView material instead.
    // (Ghostty TransparentTitlebarTerminalWindow — same private view class names.)
    let tahoe = is_macos_tahoe_or_newer();
    hide_opaque_titlebar_fills(&titlebar_container, tahoe);

    titlebar_view.setWantsLayer(true);
    if let Some(layer) = titlebar_view.layer() {
        let clear = NSColor::clearColor();
        layer.setBackgroundColor(Some(&clear.CGColor()));
    }
}

fn is_macos_tahoe_or_newer() -> bool {
    let v = NSProcessInfo::processInfo().operatingSystemVersion();
    v.majorVersion >= 26
}

fn hide_opaque_titlebar_fills(root: &NSView, tahoe: bool) {
    let name = class_name(root);
    if should_hide_titlebar_fill(&name, tahoe) {
        root.setHidden(true);
    }
    for child in root.subviews().iter() {
        hide_opaque_titlebar_fills(&child, tahoe);
    }
}

fn should_hide_titlebar_fill(class_name: &str, tahoe: bool) -> bool {
    if class_name.contains("TitlebarBackground") || class_name == "NSTitlebarBackgroundView" {
        return true;
    }
    if class_name.contains("GlassEffect")
        || class_name == "NSGlassEffectView"
        || class_name == "NSSubduedGlassEffectView"
    {
        return true;
    }
    // Ventura–Sequoia: the material view paints the opaque bar.
    !tahoe && (class_name == "NSVisualEffectView" || class_name.ends_with("VisualEffectView"))
}

fn class_name(view: &NSView) -> String {
    view.class().name().to_string_lossy().into_owned()
}

/// Retitle the application menu after muda installs it.
///
/// When running as `TableX.app` (`CFBundleName = TableX`), AppKit already shows
/// "TableX". When running the bare `tablex` binary, this may or may not stick on
/// recent macOS — prefer `scripts/run-mac.sh` / the release `.app`.
fn force_app_menu_title(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    let Some(main_menu) = app.mainMenu() else {
        return;
    };
    let Some(app_item) = main_menu.itemAtIndex(0) else {
        return;
    };
    let title = NSString::from_str(APP_MENU_TITLE);
    if app_item.title().to_string() != APP_MENU_TITLE {
        app_item.setTitle(&title);
    }
    if let Some(submenu) = app_item.submenu() {
        if submenu.title().to_string() != APP_MENU_TITLE {
            submenu.setTitle(&title);
        }
    }
}

fn ns_window_from_handle(handle: AppKitWindowHandle) -> Option<objc2::rc::Retained<NSWindow>> {
    let ns_view_ptr = handle.ns_view.as_ptr().cast::<NSView>();
    if ns_view_ptr.is_null() {
        return None;
    }
    // SAFETY: pointer from the windowing system; valid for the window lifetime.
    let ns_view = unsafe { ns_view_ptr.as_ref()? };
    ns_view.window()
}

/// egui temp-data key that `tablex-ui` reads for the full-screen reveal inset.
pub const FULLSCREEN_TOP_INSET_ID: &str = "tablex.fullscreen_top_inset";

/// In native full screen, AppKit shows the title bar in a separate window that slides
/// down over our content when the menu bar is revealed. Measure how far it overlaps the
/// main window (AppKit points) so the UI can push the toolbar below it, like TablePlus.
pub fn fullscreen_top_inset(frame: &Frame) -> f32 {
    let Some(mtm) = MainThreadMarker::new() else {
        return 0.0;
    };
    let Ok(handle) = frame.window_handle() else {
        return 0.0;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return 0.0;
    };
    let Some(main) = ns_window_from_handle(appkit) else {
        return 0.0;
    };
    if !main.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return 0.0;
    }
    let main_frame = main.frame();
    let main_top = main_frame.origin.y + main_frame.size.height;
    let app = NSApplication::sharedApplication(mtm);
    let mut inset: f64 = 0.0;
    for w in app.windows().iter() {
        if std::ptr::eq(&*w, &*main) || !w.isVisible() {
            continue;
        }
        let name = w.class().name().to_string_lossy().into_owned();
        if !name.contains("FullScreen") {
            continue;
        }
        let f = w.frame();
        let overlap = main_top - f.origin.y;
        if overlap > 0.0 && overlap < 200.0 && f.size.width >= main_frame.size.width * 0.5 {
            inset = inset.max(overlap);
        }
    }
    inset as f32
}
