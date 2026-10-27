//! Full-screen title-bar overlap, decided from a fresh AppKit snapshot.
//!
//! Callers live in `macos.rs`, which Linux and Windows builds do not compile.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]
//!
//! In native full screen the menu bar and the title bar live in a separate
//! `NSToolbarFullScreenWindow`. When that window is revealed it sits just
//! below the menu bar, so the distance from the screen top down to the
//! window's bottom is menu-bar height plus title-bar height (about 62 pt on
//! the machine this was measured on). The UI reserves that distance and the
//! toolbar slides down with the reveal.
//!
//! A Space swipe can leave a mid-transition frame (often about one menu bar
//! tall) looking like overlap while the title bar is actually hidden. The
//! decision below trusts only a toolbar window that is visible, on the active
//! Space, occlusion-visible, and whose frame really intersects the screen.
//! Anything else — including a cached inset — is 0.

/// AppKit point rectangle. Origin is the bottom-left, `y` grows upward.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RectPt {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl RectPt {
    pub(crate) fn max_x(self) -> f64 {
        self.x + self.w
    }

    pub(crate) fn max_y(self) -> f64 {
        self.y + self.h
    }

    /// Positive area overlap. A window parked exactly on the screen top
    /// (hidden title bar) does not intersect.
    pub(crate) fn intersects(self, other: Self) -> bool {
        self.w > 0.0
            && self.h > 0.0
            && other.w > 0.0
            && other.h > 0.0
            && self.x < other.max_x()
            && self.max_x() > other.x
            && self.y < other.max_y()
            && self.max_y() > other.y
    }
}

/// One AppKit window that might be the sliding full-screen title bar.
#[derive(Clone, Debug)]
pub(crate) struct WindowGeom {
    pub class_name: String,
    pub visible: bool,
    pub on_active_space: bool,
    pub occlusion_visible: bool,
    pub alpha: f64,
    pub frame: RectPt,
}

/// Everything the inset is derived from, sampled on this frame.
/// `layout_top_inset` and `content_top_gap` are logged only — a Space
/// transition can leave `contentLayoutRect` stuck, so it is not the inset.
#[derive(Clone, Debug)]
pub(crate) struct InsetInputs {
    pub fullscreen: bool,
    pub main_on_active_space: bool,
    pub main_occlusion_visible: bool,
    pub main_frame: RectPt,
    pub screen_frame: RectPt,
    pub visible_frame_top: f64,
    pub layout_top_inset: f64,
    pub content_top_gap: f64,
    pub windows: Vec<WindowGeom>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WindowNote {
    pub class_name: String,
    pub visible: bool,
    pub on_active_space: bool,
    pub occlusion_visible: bool,
    pub alpha: f64,
    pub frame: RectPt,
    pub raw_overlap: f64,
    pub intersects_screen: bool,
    pub counted: bool,
    pub reason: &'static str,
}

#[derive(Clone, Debug)]
pub(crate) struct InsetEvaluation {
    pub inset_pt: f64,
    pub notes: Vec<WindowNote>,
}

const MAX_REVEAL_PT: f64 = 200.0;
const MIN_OVERLAP_PT: f64 = 0.5;

pub(crate) fn evaluate(inputs: &InsetInputs) -> InsetEvaluation {
    let mut notes = Vec::with_capacity(inputs.windows.len());
    if !inputs.fullscreen {
        return InsetEvaluation {
            inset_pt: 0.0,
            notes,
        };
    }
    if !inputs.main_on_active_space || !inputs.main_occlusion_visible {
        for window in &inputs.windows {
            notes.push(note(window, inputs.screen_frame, "main-not-on-screen"));
        }
        return InsetEvaluation {
            inset_pt: 0.0,
            notes,
        };
    }
    if inputs.screen_frame.w < 1.0 || inputs.screen_frame.h < 1.0 {
        return InsetEvaluation {
            inset_pt: 0.0,
            notes,
        };
    }

    let toolbar_present = inputs
        .windows
        .iter()
        .any(|window| is_toolbar_fullscreen(&window.class_name));
    let mut inset = 0.0_f64;
    for window in &inputs.windows {
        let eligible = if toolbar_present {
            is_toolbar_fullscreen(&window.class_name)
        } else {
            is_fallback_fullscreen(&window.class_name)
        };
        if !eligible {
            notes.push(note(
                window,
                inputs.screen_frame,
                skip_reason(&window.class_name, toolbar_present),
            ));
            continue;
        }
        match shown_overlap(window, inputs.screen_frame) {
            Ok(overlap) => {
                inset = inset.max(overlap);
                notes.push(WindowNote {
                    class_name: window.class_name.clone(),
                    visible: window.visible,
                    on_active_space: window.on_active_space,
                    occlusion_visible: window.occlusion_visible,
                    alpha: window.alpha,
                    frame: window.frame,
                    raw_overlap: overlap,
                    intersects_screen: true,
                    counted: true,
                    reason: "shown",
                });
            }
            Err(reason) => notes.push(note(window, inputs.screen_frame, reason)),
        }
    }

    InsetEvaluation {
        inset_pt: inset,
        notes,
    }
}

pub(crate) fn debug_line(
    inputs: &InsetInputs,
    evaluation: &InsetEvaluation,
    pinned: bool,
) -> String {
    let screen_top = inputs.screen_frame.max_y();
    let mut line = format!(
        "fullscreen={} main_space={} main_occ={} screen_top={screen_top:.1} visible_top={:.1} main_top={:.1} main=({:.0},{:.0},{:.0},{:.0}) layout_top={:.1} content_gap={:.1} pinned={}",
        inputs.fullscreen as u8,
        inputs.main_on_active_space as u8,
        inputs.main_occlusion_visible as u8,
        inputs.visible_frame_top,
        inputs.main_frame.max_y(),
        inputs.main_frame.x,
        inputs.main_frame.y,
        inputs.main_frame.w,
        inputs.main_frame.h,
        inputs.layout_top_inset,
        inputs.content_top_gap,
        pinned as u8,
    );
    if evaluation.notes.is_empty() {
        line.push_str(" | no-fullscreen-window");
    }
    for note in &evaluation.notes {
        line.push_str(&format!(
            " | {} vis={} space={} occ={} alpha={:.2} frame=({:.1},{:.1},{:.1},{:.1}) overlap={:.1} intersect={} counted={} ({})",
            note.class_name,
            note.visible as u8,
            note.on_active_space as u8,
            note.occlusion_visible as u8,
            note.alpha,
            note.frame.x,
            note.frame.y,
            note.frame.w,
            note.frame.h,
            note.raw_overlap,
            note.intersects_screen as u8,
            note.counted as u8,
            note.reason,
        ));
    }
    line
}

fn note(window: &WindowGeom, screen: RectPt, reason: &'static str) -> WindowNote {
    WindowNote {
        class_name: window.class_name.clone(),
        visible: window.visible,
        on_active_space: window.on_active_space,
        occlusion_visible: window.occlusion_visible,
        alpha: window.alpha,
        frame: window.frame,
        raw_overlap: raw_overlap(window.frame, screen),
        intersects_screen: window.frame.intersects(screen),
        counted: false,
        reason,
    }
}

fn raw_overlap(frame: RectPt, screen: RectPt) -> f64 {
    screen.max_y() - frame.y
}

/// Title bar is on screen only when this returns the overlap in points.
fn shown_overlap(window: &WindowGeom, screen: RectPt) -> Result<f64, &'static str> {
    if !window.visible {
        return Err("hidden");
    }
    if !window.on_active_space {
        return Err("off-space");
    }
    if !window.occlusion_visible {
        return Err("occluded");
    }
    if window.alpha <= 0.05 {
        return Err("transparent");
    }
    if window.frame.w < screen.w * 0.5 {
        return Err("too-narrow");
    }
    if !window.frame.intersects(screen) {
        return Err("off-screen");
    }
    let screen_top = screen.max_y();
    // Hidden title bar is parked at or above the screen top.
    if window.frame.y >= screen_top - MIN_OVERLAP_PT {
        return Err("above-screen");
    }
    let overlap = screen_top - window.frame.y;
    // A full-display transition window has a huge overlap. The real title bar
    // only ever covers the top strip (menu bar + ~32 pt title bar).
    if overlap >= MAX_REVEAL_PT {
        return Err("too-tall");
    }
    // Must sit in the top band, not somewhere else on the display.
    if window.frame.max_y() <= screen_top - MAX_REVEAL_PT {
        return Err("below-top-band");
    }
    if overlap <= MIN_OVERLAP_PT {
        return Err("no-overlap");
    }
    Ok(overlap)
}

fn is_transient(name: &str) -> bool {
    name.contains("Transition") || name.contains("Snapshot") || name.contains("Overlay")
}

fn is_toolbar_fullscreen(name: &str) -> bool {
    if is_transient(name) || !name.contains("FullScreen") {
        return false;
    }
    name.contains("Toolbar") || name.contains("Titlebar") || name.contains("TitleBar")
}

fn is_fallback_fullscreen(name: &str) -> bool {
    name.contains("FullScreen") && !is_transient(name) && !is_toolbar_fullscreen(name)
}

fn skip_reason(name: &str, toolbar_present: bool) -> &'static str {
    if is_transient(name) {
        "transition-window"
    } else if toolbar_present && !is_toolbar_fullscreen(name) {
        "not-toolbar"
    } else {
        "ignored"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen() -> RectPt {
        RectPt {
            x: 0.0,
            y: 0.0,
            w: 1728.0,
            h: 1117.0,
        }
    }

    fn inputs(windows: Vec<WindowGeom>) -> InsetInputs {
        let screen = screen();
        InsetInputs {
            fullscreen: true,
            main_on_active_space: true,
            main_occlusion_visible: true,
            main_frame: screen,
            screen_frame: screen,
            visible_frame_top: screen.max_y(),
            layout_top_inset: 0.0,
            content_top_gap: 0.0,
            windows,
        }
    }

    fn toolbar(class: &str, y: f64, h: f64) -> WindowGeom {
        WindowGeom {
            class_name: class.to_string(),
            visible: true,
            on_active_space: true,
            occlusion_visible: true,
            alpha: 1.0,
            frame: RectPt {
                x: 0.0,
                y,
                w: 1728.0,
                h,
            },
        }
    }

    #[test]
    fn hidden_title_bar_above_the_screen_is_zero() {
        // Parked at the screen top: the verified "menu hidden" position.
        let hidden = toolbar("NSToolbarFullScreenWindow", 1117.0, 32.0);
        let evaluation = evaluate(&inputs(vec![hidden]));
        assert!(evaluation.inset_pt.abs() < 0.01, "{}", evaluation.inset_pt);
        assert!(!evaluation.notes[0].counted);
    }

    #[test]
    fn revealed_title_bar_includes_the_menu_bar_gap() {
        // Bottom of the 32 pt title bar is 62 pt below the screen top
        // (menu bar + title bar). This is the value measured on macOS 26.
        let shown = toolbar("NSToolbarFullScreenWindow", 1117.0 - 62.0, 32.0);
        let evaluation = evaluate(&inputs(vec![shown]));
        assert!(
            (evaluation.inset_pt - 62.0).abs() < 0.01,
            "{}",
            evaluation.inset_pt
        );
        assert!(evaluation.notes[0].counted);
        assert_eq!(evaluation.notes[0].reason, "shown");
    }

    #[test]
    fn slide_keeps_intermediate_overlaps() {
        let mid = toolbar("NSToolbarFullScreenWindow", 1117.0 - 28.0, 32.0);
        let evaluation = evaluate(&inputs(vec![mid]));
        assert!((evaluation.inset_pt - 28.0).abs() < 0.01);
    }

    #[test]
    fn occluded_or_off_space_title_bar_is_zero_even_if_the_frame_overlaps() {
        let mut stuck = toolbar("NSToolbarFullScreenWindow", 1117.0 - 28.0, 32.0);
        stuck.occlusion_visible = false;
        assert!(evaluate(&inputs(vec![stuck.clone()])).inset_pt.abs() < 0.01);

        stuck.occlusion_visible = true;
        stuck.on_active_space = false;
        assert!(evaluate(&inputs(vec![stuck.clone()])).inset_pt.abs() < 0.01);

        stuck.on_active_space = true;
        stuck.visible = false;
        assert!(evaluate(&inputs(vec![stuck.clone()])).inset_pt.abs() < 0.01);

        stuck.visible = true;
        stuck.alpha = 0.0;
        assert!(evaluate(&inputs(vec![stuck])).inset_pt.abs() < 0.01);
    }

    #[test]
    fn main_window_off_the_active_space_forces_zero() {
        let shown = toolbar("NSToolbarFullScreenWindow", 1117.0 - 62.0, 32.0);
        let mut snapshot = inputs(vec![shown]);
        snapshot.main_on_active_space = false;
        assert!(evaluate(&snapshot).inset_pt.abs() < 0.01);
        snapshot.main_on_active_space = true;
        snapshot.main_occlusion_visible = false;
        assert!(evaluate(&snapshot).inset_pt.abs() < 0.01);
    }

    #[test]
    fn stale_main_frame_does_not_invent_overlap_past_the_screen_top() {
        // Old formula used main_top - origin.y. A main window whose frame
        // still pokes above the screen made a hidden title bar look reserved.
        let hidden = toolbar("NSToolbarFullScreenWindow", 1117.0, 32.0);
        let mut snapshot = inputs(vec![hidden]);
        snapshot.main_frame.h = 1117.0 + 28.0;
        let evaluation = evaluate(&snapshot);
        assert!(evaluation.inset_pt.abs() < 0.01, "{}", evaluation.inset_pt);
    }

    #[test]
    fn transition_overlay_does_not_count_when_the_title_bar_is_hidden() {
        let hidden = toolbar("NSToolbarFullScreenWindow", 1117.0, 32.0);
        let overlay = toolbar("_NSFullScreenTransitionOverlayWindow", 1117.0 - 28.0, 28.0);
        let evaluation = evaluate(&inputs(vec![hidden, overlay]));
        assert!(evaluation.inset_pt.abs() < 0.01, "{}", evaluation.inset_pt);
        assert!(evaluation
            .notes
            .iter()
            .any(|note| note.reason == "transition-window"));
    }

    #[test]
    fn fallback_fullscreen_window_still_reveals_when_no_toolbar_window_exists() {
        let companion = toolbar("NSFullScreenMenuBarCompanionWindow", 1117.0 - 62.0, 32.0);
        let evaluation = evaluate(&inputs(vec![companion]));
        assert!((evaluation.inset_pt - 62.0).abs() < 0.01);
    }

    #[test]
    fn windowed_mode_is_zero() {
        let shown = toolbar("NSToolbarFullScreenWindow", 1117.0 - 62.0, 32.0);
        let mut snapshot = inputs(vec![shown]);
        snapshot.fullscreen = false;
        assert!(evaluate(&snapshot).inset_pt.abs() < 0.01);
    }

    #[test]
    fn full_display_overlay_is_not_a_title_bar() {
        let giant = toolbar("NSToolbarFullScreenWindow", 0.0, 1117.0);
        assert!(evaluate(&inputs(vec![giant])).inset_pt.abs() < 0.01);
    }

    #[test]
    fn debug_line_names_the_inset_inputs() {
        let shown = toolbar("NSToolbarFullScreenWindow", 1117.0 - 62.0, 32.0);
        let snapshot = inputs(vec![shown]);
        let evaluation = evaluate(&snapshot);
        let line = debug_line(&snapshot, &evaluation, false);
        assert!(line.contains("screen_top=1117.0"), "{line}");
        assert!(line.contains("NSToolbarFullScreenWindow"), "{line}");
        assert!(line.contains("counted=1"), "{line}");
        assert!(line.contains("overlap=62.0"), "{line}");
        assert!(line.contains("vis=1"), "{line}");
        assert!(line.contains("occ=1"), "{line}");
        assert!(line.contains("layout_top="), "{line}");
    }
}
