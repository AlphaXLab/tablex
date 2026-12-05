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

use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use eframe::egui::Context;
use eframe::Frame;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationDidBecomeActiveNotification, NSColor, NSTitlebarSeparatorStyle,
    NSView, NSWindow, NSWindowButton, NSWindowDidBecomeKeyNotification,
    NSWindowDidBecomeMainNotification, NSWindowDidChangeOcclusionStateNotification,
    NSWindowDidEnterFullScreenNotification, NSWindowDidExitFullScreenNotification,
    NSWindowOcclusionState, NSWindowStyleMask, NSWindowTitleVisibility,
    NSWindowWillEnterFullScreenNotification, NSWindowWillExitFullScreenNotification, NSWorkspace,
    NSWorkspaceActiveSpaceDidChangeNotification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNotificationName, NSProcessInfo, NSString,
};
use raw_window_handle::{AppKitWindowHandle, HasWindowHandle, RawWindowHandle};

use crate::fullscreen_inset::{self, InsetInputs, RectPt, WindowGeom};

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

/// egui temp-data key that `tablex-ui` reads for the full-screen menu inset.
pub const FULLSCREEN_TOP_INSET_ID: &str = "tablex.fullscreen_top_inset";

/// `0..=1` fraction of the full-screen title bar that is on screen.
/// `tablex-ui` multiplies the windowed traffic-light gap by this so the icons
/// slide aside only while the lights are actually in the toolbar.
pub const FULLSCREEN_REVEAL_ID: &str = "tablex.fullscreen_traffic_reveal";

/// Set when the standard window buttons are not in the AppKit title bar.
/// `set_traffic_lights_position` would then treat the content view as the
/// title bar and squash it. `tablex-ui` skips that call while this is set.
pub const TRAFFIC_LIGHTS_DEFER_ID: &str = "tablex.traffic_lights_defer";

/// What one frame of full-screen chrome measurement decided.
pub struct FullscreenChrome {
    /// Menu-bar coverage, in AppKit points. Divide by the egui zoom factor
    /// before using it as a layout inset. Zero when the menu is hidden.
    pub inset_pt: f32,
    /// `0` hidden … `1` title bar fully on screen.
    pub reveal: f32,
    /// Traffic lights are not in the windowed title bar; don't run eframe's
    /// positioner this frame.
    pub defer_windowed_lights: bool,
}

/// How long to keep sampling after a Space / occlusion / activation change.
/// The title bar finishes hiding after `NSWorkspaceActiveSpaceDidChange` fires,
/// and nothing else notifies us when that animation ends.
const RESAMPLE_BURST: Duration = Duration::from_millis(1500);

struct BurstUntil {
    until: Option<Instant>,
}

fn burst_state() -> &'static Mutex<BurstUntil> {
    static BURST: Mutex<BurstUntil> = Mutex::new(BurstUntil { until: None });
    &BURST
}

fn arm_inset_burst() {
    let until = Instant::now() + RESAMPLE_BURST;
    let mut guard = burst_state().lock().unwrap_or_else(|err| err.into_inner());
    if guard.until.map(|current| until > current).unwrap_or(true) {
        guard.until = Some(until);
    }
}

/// True while a recent Space / focus / occlusion notification asked us to
/// resample the title-bar inset every frame.
pub fn inset_burst_active() -> bool {
    let guard = burst_state().lock().unwrap_or_else(|err| err.into_inner());
    guard.until.is_some_and(|until| Instant::now() < until)
}

/// Listen for the transitions that move the full-screen title bar without
/// sending an input event. The block only wakes egui; the inset itself is
/// recomputed from the live window frames on the next frame.
pub fn install_inset_observers(ctx: &Context) {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let ctx = ctx.clone();
    let block = block2::RcBlock::new(move |_note: NonNull<NSNotification>| {
        arm_inset_burst();
        ctx.request_repaint();
    });
    // The center retains the block, but dropping our `RcBlock` would release
    // that retain. Leak one copy for the process lifetime.
    let block = Box::leak(Box::new(block));

    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: these are process-lifetime AppKit constants.
    observe(
        &center,
        unsafe { NSWindowDidChangeOcclusionStateNotification },
        block,
    );
    observe(&center, unsafe { NSWindowDidBecomeKeyNotification }, block);
    observe(&center, unsafe { NSWindowDidBecomeMainNotification }, block);
    observe(
        &center,
        unsafe { NSWindowWillEnterFullScreenNotification },
        block,
    );
    observe(
        &center,
        unsafe { NSWindowDidEnterFullScreenNotification },
        block,
    );
    observe(
        &center,
        unsafe { NSWindowWillExitFullScreenNotification },
        block,
    );
    observe(
        &center,
        unsafe { NSWindowDidExitFullScreenNotification },
        block,
    );
    observe(
        &center,
        unsafe { NSApplicationDidBecomeActiveNotification },
        block,
    );

    let workspace = NSWorkspace::sharedWorkspace();
    let workspace_center = workspace.notificationCenter();
    observe(
        &workspace_center,
        unsafe { NSWorkspaceActiveSpaceDidChangeNotification },
        block,
    );
}

fn observe(
    center: &NSNotificationCenter,
    name: &NSNotificationName,
    block: &block2::RcBlock<dyn Fn(NonNull<NSNotification>)>,
) {
    // SAFETY: `name` is an AppKit notification constant; the block is `'static`
    // and only calls `request_repaint` (safe off the AppKit types). Queue is
    // nil so the block runs on the posting thread, which is the main thread
    // for these notifications.
    let token =
        unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, block) };
    // Releasing the token removes the observer.
    std::mem::forget(token);
}

/// In native full screen, AppKit shows the traffic lights in a separate window
/// that slides down with the menu bar. Measure that window (AppKit points) and
/// park the buttons in our toolbar row.
///
/// The returned inset is only the menu bar — the gap above the title-bar
/// window — so the toolbar sits directly under the menu instead of below a
/// second strip. It is 0 whenever that window is not actually on screen, so a
/// Space swipe cannot leave a reserved strip behind.
pub fn fullscreen_chrome(frame: &Frame, zoom: f32) -> FullscreenChrome {
    let none = FullscreenChrome {
        inset_pt: 0.0,
        reveal: 0.0,
        defer_windowed_lights: false,
    };
    let Some(mtm) = MainThreadMarker::new() else {
        return none;
    };
    let Ok(handle) = frame.window_handle() else {
        return none;
    };
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return none;
    };
    let Some(main) = ns_window_from_handle(appkit) else {
        return none;
    };

    let fullscreen = main.styleMask().contains(NSWindowStyleMask::FullScreen);
    let main_frame = rect_pt(main.frame());
    let main_on_space = main.isOnActiveSpace();
    let main_occlusion = main
        .occlusionState()
        .contains(NSWindowOcclusionState::Visible);
    let screen = main.screen();
    // No screen means the window is off-display. Falling back to the main
    // window frame can invent a menu-bar-sized overlap from a stale frame.
    let screen_frame = screen
        .as_ref()
        .map(|screen| rect_pt(screen.frame()))
        .unwrap_or(RectPt {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        });
    let visible_frame_top = screen
        .as_ref()
        .map(|screen| {
            let visible = screen.visibleFrame();
            visible.origin.y + visible.size.height
        })
        .unwrap_or(screen_frame.max_y());
    let layout_top_inset = if fullscreen {
        layout_top_inset(&main)
    } else {
        0.0
    };
    let content_top_gap = if fullscreen {
        content_top_gap(&main)
    } else {
        0.0
    };

    let mut windows = Vec::new();
    let mut overlays: Vec<objc2::rc::Retained<NSWindow>> = Vec::new();
    if fullscreen {
        let app = NSApplication::sharedApplication(mtm);
        for window in app.windows().iter() {
            if std::ptr::eq(&*window, &*main) {
                continue;
            }
            let class_name = window.class().name().to_string_lossy().into_owned();
            if !class_name.contains("FullScreen")
                && !class_name.contains("Toolbar")
                && !class_name.contains("Titlebar")
                && !class_name.contains("TitleBar")
            {
                continue;
            }
            if fullscreen_inset::is_fullscreen_overlay(&class_name) {
                overlays.push(window.clone());
            }
            windows.push(WindowGeom {
                class_name,
                visible: window.isVisible(),
                on_active_space: window.isOnActiveSpace(),
                occlusion_visible: window
                    .occlusionState()
                    .contains(NSWindowOcclusionState::Visible),
                alpha: window.alphaValue(),
                frame: rect_pt(window.frame()),
            });
        }
    }

    let inputs = InsetInputs {
        fullscreen,
        main_on_active_space: main_on_space,
        main_occlusion_visible: main_occlusion,
        main_frame,
        screen_frame,
        visible_frame_top,
        layout_top_inset,
        content_top_gap,
        windows,
    };
    let evaluation = fullscreen_inset::evaluate(&inputs);
    let screen_ok = screen_frame.w >= 1.0 && screen_frame.h >= 1.0;
    if fullscreen && main_on_space && main_occlusion && screen_ok {
        let titlebar = evaluation
            .notes
            .iter()
            .find(|note| note.counted)
            .map(|note| note.frame);
        // Pull the buttons into our toolbar before clearing the overlay, so
        // the clear cannot hide them inside the system title-bar view.
        position_fullscreen_traffic_lights(&main, screen_frame, titlebar, zoom);
        for overlay in &overlays {
            clear_fullscreen_overlay(&main, overlay);
        }
    } else if fullscreen {
        hide_parked_traffic_lights(&main);
    } else {
        restore_windowed_traffic_lights(&main);
    }
    // A Space transition can leave the content view short by a menu bar even
    // after the title bar has hidden, which paints a black strip. Put the view
    // back only while the title bar is hidden — during a reveal the spacer
    // tracks the slide, and rewriting the view would fight it.
    let titlebar_showing = evaluation.reveal > 0.02 || evaluation.inset_pt > 0.5;
    let pinned = fullscreen
        && main_on_space
        && main_occlusion
        && !titlebar_showing
        && repair_content_top_gap(&main);
    log_inset_change(evaluation.inset_pt, &inputs, &evaluation, pinned);
    FullscreenChrome {
        inset_pt: evaluation.inset_pt as f32,
        reveal: evaluation.reveal as f32,
        defer_windowed_lights: !traffic_lights_in_titlebar(&main),
    }
}

fn theme_frame(window: &NSWindow) -> Option<objc2::rc::Retained<NSView>> {
    let content = window.contentView()?;
    // SAFETY: main thread; the content view keeps its superview alive.
    unsafe { content.superview() }
}

/// View that covers the full-screen window, which is where the buttons have
/// to live so they aren't clipped. The theme frame normally does; if AppKit
/// has shrunk it, fall back to the content view.
fn button_host(window: &NSWindow) -> Option<objc2::rc::Retained<NSView>> {
    let content = window.contentView()?;
    if let Some(theme) = theme_frame(window) {
        let theme_h = theme.bounds().size.height;
        let window_h = window.frame().size.height;
        if window_h <= 1.0 || theme_h + 1.0 >= window_h * 0.9 {
            return Some(theme);
        }
    }
    Some(content)
}

fn standard_buttons(
    window: &NSWindow,
) -> Option<(
    objc2::rc::Retained<objc2_app_kit::NSButton>,
    objc2::rc::Retained<objc2_app_kit::NSButton>,
    objc2::rc::Retained<objc2_app_kit::NSButton>,
)> {
    Some((
        window.standardWindowButton(NSWindowButton::CloseButton)?,
        window.standardWindowButton(NSWindowButton::MiniaturizeButton)?,
        window.standardWindowButton(NSWindowButton::ZoomButton)?,
    ))
}

fn superview_is(view: &NSView, parent: &NSView) -> bool {
    // SAFETY: main thread; `view` is retained by the caller.
    unsafe { view.superview() }.is_some_and(|current| std::ptr::eq(&*current, parent))
}

fn traffic_lights_in_titlebar(window: &NSWindow) -> bool {
    let Some(close) = window.standardWindowButton(NSWindowButton::CloseButton) else {
        return true;
    };
    // SAFETY: main thread; the button keeps its superview alive.
    let Some(parent) = (unsafe { close.superview() }) else {
        return true;
    };
    let name = class_name(&parent);
    name.contains("Titlebar") || name.contains("TitleBar")
}

struct LightSpacing {
    mini_dx: f64,
    zoom_dx: f64,
}

fn spacing_slot() -> &'static Mutex<Option<LightSpacing>> {
    static SPACING: Mutex<Option<LightSpacing>> = Mutex::new(None);
    &SPACING
}

fn shared_origin_dx(anchor: &NSView, other: &NSView) -> Option<f64> {
    // SAFETY: main thread; both views are retained by the caller.
    let anchor_parent = unsafe { anchor.superview() }?;
    let other_parent = unsafe { other.superview() }?;
    if !std::ptr::eq(&*anchor_parent, &*other_parent) {
        return None;
    }
    Some(other.frame().origin.x - anchor.frame().origin.x)
}

fn remember_spacing(close: &NSView, mini: &NSView, zoom: &NSView) {
    let Some(mini_dx) = shared_origin_dx(close, mini) else {
        return;
    };
    let Some(zoom_dx) = shared_origin_dx(close, zoom) else {
        return;
    };
    if mini_dx <= 1.0 || zoom_dx <= mini_dx {
        return;
    }
    let mut guard = spacing_slot().lock().unwrap_or_else(|err| err.into_inner());
    *guard = Some(LightSpacing { mini_dx, zoom_dx });
}

fn button_spacing() -> (f64, f64) {
    let guard = spacing_slot().lock().unwrap_or_else(|err| err.into_inner());
    // macOS lays the three buttons on a 20 pt pitch. Used until we have
    // measured a live cluster (they share a superview only before we move them).
    guard
        .as_ref()
        .map(|spacing| (spacing.mini_dx, spacing.zoom_dx))
        .unwrap_or((20.0, 40.0))
}

fn set_buttons_hidden(close: &NSView, mini: &NSView, zoom: &NSView, hidden: bool) {
    close.setHidden(hidden);
    mini.setHidden(hidden);
    zoom.setHidden(hidden);
}

fn reparent_onto(parent: &NSView, button: &NSView) {
    if superview_is(button, parent) {
        return;
    }
    button.removeFromSuperview();
    parent.addSubview(button);
}

/// Move the traffic lights onto the main window and center them in the toolbar.
///
/// eframe refuses to position them while `NSWindowStyleMask::FullScreen` is
/// set, because AppKit has reparented the buttons into `NSToolbarFullScreenWindow`.
/// That window is only a title-bar tall, so a button centered in it sits above
/// our 52 pt row. Hosting the buttons on the theme frame (the content view's
/// superview, the same place a normal title bar lives) lets us center them on
/// the toolbar without resizing AppKit's overlay — resizing that window would
/// corrupt the next frame's inset measurement and the Space-swipe fix.
fn position_fullscreen_traffic_lights(
    main: &NSWindow,
    screen: RectPt,
    titlebar: Option<RectPt>,
    zoom: f32,
) {
    let Some(theme) = button_host(main) else {
        return;
    };
    let Some((close, mini, zoom_btn)) = standard_buttons(main) else {
        return;
    };
    let Some(titlebar) = titlebar else {
        if superview_is(&close, &theme) {
            set_buttons_hidden(&close, &mini, &zoom_btn, true);
        }
        return;
    };

    remember_spacing(&close, &mini, &zoom_btn);
    let zoom = f64::from(zoom.max(0.5));
    let toolbar_h = f64::from(tablex_ui::theme::TOOLBAR_H_MACOS) * zoom;
    let left = f64::from(tablex_ui::theme::TOOLBAR_TRAFFIC_LEFT) * zoom;
    let center_from_screen_top =
        fullscreen_inset::traffic_center_from_top(titlebar, screen, toolbar_h);
    let button_h = close.frame().size.height;
    if center_from_screen_top + button_h * 0.5 < 0.5 {
        if superview_is(&close, &theme) {
            set_buttons_hidden(&close, &mini, &zoom_btn, true);
        }
        return;
    }

    reparent_onto(&theme, &close);
    reparent_onto(&theme, &mini);
    reparent_onto(&theme, &zoom_btn);
    set_buttons_hidden(&close, &mini, &zoom_btn, false);

    let (mini_dx, zoom_dx) = button_spacing();
    let win = rect_pt(main.frame());
    // `traffic_center_from_top` is measured from the screen top. Convert it
    // into the host view's coordinate space (theme frame or content view).
    let window_top_gap = (screen.max_y() - win.max_y()).max(0.0);
    let host_top_gap = if main
        .contentView()
        .is_some_and(|content| std::ptr::eq(&*content, &*theme))
    {
        window_top_gap + content_top_gap(main).max(0.0)
    } else {
        window_top_gap
    };
    let top_margin = center_from_screen_top - button_h * 0.5 - host_top_gap;
    place_button(&theme, &close, left, top_margin);
    place_button(&theme, &mini, left + mini_dx, top_margin);
    place_button(&theme, &zoom_btn, left + zoom_dx, top_margin);
}

fn place_button(parent: &NSView, button: &NSView, x: f64, top_margin: f64) {
    let bounds = parent.bounds();
    let mut frame = button.frame();
    let y = if parent.isFlipped() {
        bounds.origin.y + top_margin
    } else {
        bounds.origin.y + bounds.size.height - top_margin - frame.size.height
    };
    let origin = objc2_foundation::NSPoint {
        x: bounds.origin.x + x,
        y,
    };
    if (frame.origin.x - origin.x).abs() < 0.2 && (frame.origin.y - origin.y).abs() < 0.2 {
        return;
    }
    frame.origin = origin;
    button.setFrame(frame);
}

fn hide_parked_traffic_lights(main: &NSWindow) {
    let Some(theme) = button_host(main) else {
        return;
    };
    let Some((close, mini, zoom_btn)) = standard_buttons(main) else {
        return;
    };
    if superview_is(&close, &theme) {
        set_buttons_hidden(&close, &mini, &zoom_btn, true);
    }
}

fn find_titlebar_view(theme: &NSView) -> Option<objc2::rc::Retained<NSView>> {
    for child in theme.subviews().iter() {
        let name = class_name(&child);
        if is_titlebar_host(&name) {
            return Some(child);
        }
        for grandchild in child.subviews().iter() {
            let name = class_name(&grandchild);
            if is_titlebar_host(&name) {
                return Some(grandchild);
            }
        }
    }
    None
}

fn is_titlebar_host(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    // The buttons' immediate parent. Not the container: eframe walks
    // button → titlebar view → container → theme frame.
    name.contains("titlebarview") || name.contains("titlebardecoration")
}

/// Put the buttons back in the AppKit title bar after leaving full screen.
///
/// eframe must not position them while they are still children of the theme
/// frame: it would resize that view as if it were the title bar and collapse
/// the content. The defer flag covers the frame where this cannot find the
/// title bar yet.
fn restore_windowed_traffic_lights(main: &NSWindow) {
    if traffic_lights_in_titlebar(main) {
        if let Some((close, mini, zoom_btn)) = standard_buttons(main) {
            set_buttons_hidden(&close, &mini, &zoom_btn, false);
        }
        return;
    }
    let Some(theme) = theme_frame(main) else {
        return;
    };
    let Some(titlebar) = find_titlebar_view(&theme) else {
        return;
    };
    let Some((close, mini, zoom_btn)) = standard_buttons(main) else {
        return;
    };
    reparent_onto(&titlebar, &close);
    reparent_onto(&titlebar, &mini);
    reparent_onto(&titlebar, &zoom_btn);
    set_buttons_hidden(&close, &mini, &zoom_btn, false);
}

fn clear_fullscreen_overlay(main: &NSWindow, window: &NSWindow) {
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(false);
    // Once the buttons live on the main window, this overlay is only the
    // transparent sheet that used to be the traffic-light strip. It must not
    // eat toolbar clicks. While the buttons are still inside it, leave hit
    // testing alone so close / zoom keep working.
    let hosts_buttons = main
        .standardWindowButton(NSWindowButton::CloseButton)
        .and_then(|close| close.window())
        .is_some_and(|host| std::ptr::eq(&*host, window));
    window.setIgnoresMouseEvents(!hosts_buttons);
    let tahoe = is_macos_tahoe_or_newer();
    let Some(content) = window.contentView() else {
        return;
    };
    clear_overlay_tree(&content, tahoe);
    // SAFETY: main thread; the content view keeps its superview alive.
    if let Some(parent) = unsafe { content.superview() } {
        clear_overlay_tree(&parent, tahoe);
    }
}

fn clear_overlay_tree(view: &NSView, tahoe: bool) {
    let name = class_name(view);
    if should_hide_titlebar_fill(&name, tahoe) {
        view.setHidden(true);
    } else if name.contains("Titlebar") || name.contains("TitleBar") {
        clear_view_layer(view);
    }
    for child in view.subviews().iter() {
        clear_overlay_tree(&child, tahoe);
    }
}

fn clear_view_layer(view: &NSView) {
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        let clear = NSColor::clearColor();
        layer.setBackgroundColor(Some(&clear.CGColor()));
    }
}

fn rect_pt(rect: objc2_foundation::NSRect) -> RectPt {
    RectPt {
        x: rect.origin.x,
        y: rect.origin.y,
        w: rect.size.width,
        h: rect.size.height,
    }
}

/// Top inset of `contentLayoutRect` inside the content rect, in points.
/// Logged so a stuck safe-area can be seen; it is not the reserved inset.
fn layout_top_inset(window: &NSWindow) -> f64 {
    let content = window.contentRectForFrameRect(window.frame());
    let content_in_window = window.convertRectFromScreen(content);
    let layout = window.contentLayoutRect();
    let content_top = content_in_window.origin.y + content_in_window.size.height;
    let layout_top = layout.origin.y + layout.size.height;
    content_top - layout_top
}

fn content_top_gap(window: &NSWindow) -> f64 {
    let Some(content) = window.contentView() else {
        return 0.0;
    };
    // SAFETY: main thread; the content view keeps its superview alive.
    let Some(parent) = (unsafe { content.superview() }) else {
        return 0.0;
    };
    let bounds = parent.bounds();
    let frame = content.frame();
    (bounds.origin.y + bounds.size.height) - (frame.origin.y + frame.size.height)
}

/// Expand the content view back to its superview when AppKit has left a gap
/// at the top. Returns whether a frame was written.
fn repair_content_top_gap(window: &NSWindow) -> bool {
    let gap = content_top_gap(window);
    if gap <= 0.5 || gap >= 200.0 {
        return false;
    }
    let Some(content) = window.contentView() else {
        return false;
    };
    // SAFETY: main thread; same view we just measured.
    let Some(parent) = (unsafe { content.superview() }) else {
        return false;
    };
    content.setFrame(parent.bounds());
    true
}

fn debug_inset_enabled() -> bool {
    static ENABLED: Mutex<Option<bool>> = Mutex::new(None);
    let mut guard = ENABLED.lock().unwrap_or_else(|err| err.into_inner());
    *guard.get_or_insert_with(|| {
        std::env::var("TABLEX_DEBUG_INSET").ok().as_deref() == Some("1")
            || std::env::var_os("TABLEX_DEBUG_CHROME").is_some()
    })
}

fn log_inset_change(
    inset_pt: f64,
    inputs: &InsetInputs,
    evaluation: &fullscreen_inset::InsetEvaluation,
    pinned: bool,
) {
    if !debug_inset_enabled() {
        return;
    }
    struct Last {
        inset: f64,
        detail: String,
    }
    static LAST: Mutex<Option<Last>> = Mutex::new(None);
    let detail = fullscreen_inset::debug_line(inputs, evaluation, pinned);
    let mut last = LAST.lock().unwrap_or_else(|err| err.into_inner());
    let changed = match last.as_ref() {
        Some(previous) => (previous.inset - inset_pt).abs() > 0.1 || previous.detail != detail,
        None => true,
    };
    if !changed {
        return;
    }
    let previous = last
        .as_ref()
        .map(|previous| previous.inset)
        .unwrap_or(inset_pt);
    eprintln!("tablex fullscreen inset {previous:.1} -> {inset_pt:.1} pt | {detail}");
    *last = Some(Last {
        inset: inset_pt,
        detail,
    });
}
