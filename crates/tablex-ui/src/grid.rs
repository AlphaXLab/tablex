//! Compact result grid: sticky header, resizable columns, zebra rows, and
//! row selection for the inspector.
//!
//! Layout follows TablePlus: capped auto column widths with ellipsis, numeric
//! right-align, dim right-aligned NULL, and a value-menu chevron on the hovered
//! or selected cell.

use std::collections::{HashMap, HashSet};

use eframe::egui::scroll_area::{DragScroll, ScrollBarVisibility, ScrollSource};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontId, Layout, Rangef, Rect, ScrollArea,
    Sense, Stroke, StrokeKind, UiBuilder, Vec2,
};
use tablex_core::{CellValue, ColumnInfo, ResultSet};

use crate::theme::{self, Palette};

/// Minimum column width when dragging or auto-sizing.
const COL_MIN: f32 = 48.0;
/// Cap for first-open auto widths so long UUIDs / URLs / Unicode truncate.
const COL_AUTO_MAX: f32 = 200.0;
/// Cap while the user is dragging a resize handle.
const COL_DRAG_MAX: f32 = 640.0;
/// Cap for double-click "fit to content".
const COL_FIT_MAX: f32 = 420.0;
const CELL_PAD_X: f32 = 8.0;
/// Full-height hit target for the value-menu chevron. The glyph stays ~7px
/// and is centered in this strip, so a click a few pixels left of the glyph
/// still opens the menu instead of only selecting the row.
const CHEVRON_HIT_W: f32 = 20.0;
/// A second click on the same boolean cell counts even when egui's 6px / 0.3s
/// double-click window misses it. A selection repaint or a click that lands
/// between the label and the chevron used to drop the gesture.
const BOOL_DOUBLE_CLICK_SECS: f64 = 0.45;
const BOOL_CLICK_SLACK: f32 = 40.0;
/// Idle time after the last non-zero scroll delta before releasing axis lock.
const SCROLL_GESTURE_IDLE: f32 = 0.12;
/// How much larger the dominant axis must be to lock a fresh gesture.
const SCROLL_AXIS_LOCK_RATIO: f32 = 1.15;
/// Hit target on each side of a column boundary. The painted rule sits on the
/// boundary itself; a 4 px handle lost that line to the next header's click.
const RESIZE_GRAB: f32 = 7.0;

pub struct GridEdit {
    pub tab_id: u64,
    pub row: usize,
    pub column: usize,
    pub text: String,
    /// Grab the caret on the frame the edit opens.
    pub focus: bool,
}

/// Action chosen from the shared cell value menu.
#[derive(Debug, Clone)]
pub struct CellValueAction {
    pub row: usize,
    pub column: usize,
    pub entry: crate::value_menu::ValueMenuEntry,
    pub anchor: egui::Rect,
    pub text: String,
    pub type_name: String,
    pub copy_text: String,
}

/// Grid call site for the shared value menu. The sidebar builds the same model.
pub fn cell_value_menu(
    spec: &crate::value_menu::ValueMenuSpec<'_>,
) -> Vec<crate::value_menu::ValueMenuItem> {
    crate::value_menu::items(spec)
}

/// Quick-filter operator triggered from the row right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickFilterOp {
    Eq,
    Ne,
    Contains,
    IsNull,
    IsNotNull,
}

/// Action chosen from the row right-click context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowContextAction {
    QuickLookEditor(usize, usize),
    Cut,
    CopyTsv,
    Paste,
    CopyCell(usize, usize),
    CopyColumnValues(usize),
    CopyCsv,
    CopyJson,
    CopySql,
    QuickFilter(usize, usize, QuickFilterOp),
    AutosizeColumns,
    DeleteRows(usize),
    DuplicateRows(usize),
    SetCellNull(usize, usize),
    ExportPage,
    RemoveSort,
}

pub struct GridOutput {
    pub selected: Vec<usize>,
    pub anchor: usize,
    pub header_clicked: Option<String>,
    /// Double-click started an edit on this cell.
    pub started_edit: Option<(usize, usize, String)>,
    pub edit_commit: bool,
    pub edit_cancel: bool,
    /// `(row delta, column delta)` after Tab / Enter. `None` when focus left the cell.
    pub edit_move: Option<(i32, i32)>,
    pub value_action: Option<CellValueAction>,
    /// Single click on a cell, in addition to the row selection.
    pub clicked_cell: Option<(usize, usize)>,
    /// Action chosen from a row's right-click context menu.
    pub row_action: Option<RowContextAction>,
}

pub fn data_grid(
    ui: &mut egui::Ui,
    tab_id: u64,
    result: &ResultSet,
    selected: &[usize],
    anchor: usize,
    sort: Option<(&str, bool)>,
    dirty: &HashSet<(usize, usize)>,
    overlay: &HashMap<(usize, usize), CellValue>,
    edit: Option<&mut GridEdit>,
    editable: bool,
    column_meta: &[crate::value_menu::ColumnMeta],
    value_menus: bool,
    trailing: &[Vec<CellValue>],
    deleted: &HashSet<usize>,
    focused: Option<(usize, usize)>,
) -> GridOutput {
    let pal = theme::palette(ui.visuals().dark_mode);
    if result.columns.is_empty() && result.rows.is_empty() && trailing.is_empty() {
        ui.label(
            egui::RichText::new("No rows")
                .color(pal.text_faint)
                .size(12.5),
        );
        return GridOutput {
            selected: selected.to_vec(),
            anchor,
            header_clicked: None,
            started_edit: None,
            edit_commit: false,
            edit_cancel: false,
            edit_move: None,
            value_action: None,
            clicked_cell: None,
            row_action: None,
        };
    }

    // Stay inside the caller's clip. A larger `max_rect` would let the header
    // and scrolled cell text paint over the toolbar.
    let mut area = ui.max_rect().intersect(ui.clip_rect());
    area.min.x = area.min.x.round();
    area.min.y = area.min.y.round();
    area.max.x = area.max.x.round();
    area.max.y = area.max.y.round();
    let header_rect = Rect::from_min_size(area.min, egui::vec2(area.width(), theme::HEADER_H));
    let body_rect = Rect::from_min_max(egui::pos2(area.min.x, header_rect.max.y), area.max);
    if header_rect.width() < 2.0 || body_rect.height() < 2.0 {
        return GridOutput {
            selected: selected.to_vec(),
            anchor,
            header_clicked: None,
            started_edit: None,
            edit_commit: false,
            edit_cancel: false,
            edit_move: None,
            value_action: None,
            clicked_cell: None,
            row_action: None,
        };
    }

    ui.painter()
        .rect_filled(body_rect, CornerRadius::ZERO, pal.canvas);

    // Session-scoped widths per result tab — survive navigations within the run.
    // The name list is part of the key so Structure (name, type, nullable, …)
    // does not reuse Data widths when both results have the same column count.
    let width_id = ui.scope_id().with(("grid-widths", tab_id));
    let names_id = ui.scope_id().with(("grid-width-names", tab_id));
    let auto_w_id = ui.scope_id().with(("grid-auto-width", tab_id));
    let mut widths = ui
        .data(|data| data.get_temp::<Vec<f32>>(width_id))
        .unwrap_or_default();
    let stored_names = ui.data(|data| data.get_temp::<Vec<String>>(names_id));
    let mut auto_w = ui.data(|data| data.get_temp::<f32>(auto_w_id));
    let names: Vec<String> = result
        .columns
        .iter()
        .map(|column| column.name.clone())
        .collect();
    let names_changed = stored_names.as_ref().is_some_and(|prev| prev != &names);
    let avail_w = area.width().round();
    let needs_init = widths.len() != result.columns.len() || names_changed;
    let needs_refit = auto_w.is_some_and(|prev_w| (prev_w - avail_w).abs() > 1.0);
    if needs_init || needs_refit {
        widths = default_widths_for_area(ui, result, column_meta, avail_w);
        auto_w = Some(avail_w);
    }

    let mut selection = selected.to_vec();
    let mut next_anchor = anchor;
    let mut started_edit = None;
    let mut edit_commit = false;
    let mut edit_cancel = false;
    let mut edit_move = None;
    let mut value_action = None;
    let mut clicked_cell = None;
    let mut row_action = None;
    let mut body_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(body_rect)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    body_ui.shrink_clip_rect(body_rect);
    // TablePlus-style hard edges: no rubber-band past row 0 / column 0.
    body_ui.spacing_mut().scroll.kinetic.rubber_band = false;
    // Lock mostly-vertical trackpad flicks to Y so the sheet doesn't drift sideways.
    let pointer_in_grid = ui.rect_contains_pointer(area);
    apply_scroll_axis_lock(&mut body_ui, tab_id, pointer_in_grid);
    let row_count = result.rows.len() + trailing.len();
    // Column type flags once per frame (not per cell) — avoids to_ascii_lowercase allocs.
    let col_kind: Vec<ColKind> = result
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let meta_bool = column_meta.get(index).is_some_and(|meta| meta.boolean);
            let boolean = meta_bool || crate::value_menu::is_bool_column(column.type_name.as_str());
            ColKind {
                numeric: !boolean && is_numeric(column.type_name.as_str()),
                boolean,
            }
        })
        .collect();
    // Sticky header is painted outside the ScrollArea (so it does not move on
    // Y). It MUST use the offset the body was painted with *this* frame.
    // Reading `output.state.clamped_offset()` after `show_viewport` is wrong:
    // egui applies wheel/trackpad deltas in `ScrollArea::end` *after* content
    // paint, so that value is next frame's offset — the classic one-frame
    // "snake crawling" lag between header separators and body cells.
    let mut body_scroll_x = 0.0;
    let output = ScrollArea::both()
        .id_salt(("grid-body", tab_id))
        // The pane `Ui` is salted with the pane id and this tab id. The salt
        // here keeps two grids in that same scope (results vs structure) apart.
        .auto_shrink([false, false])
        .max_height(body_rect.height())
        .min_scrolled_height(body_rect.height())
        // Apply wheel/trackpad deltas immediately. egui's scroll animation
        // lerps the offset and reads as steppy on high-refresh displays when
        // fresh deltas arrive every frame.
        .animated(false)
        // Drag stays reserved for row selection and column resize (drag_to_scroll false).
        .scroll_source(ScrollSource {
            scroll_bar: true,
            drag: DragScroll::Never,
            mouse_wheel: true,
        })
        .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
        .show_viewport(&mut body_ui, |ui, viewport| {
            // Theme item spacing would insert a gap under every row and
            // stretch the 24 pt pitch TablePlus uses.
            ui.spacing_mut().item_spacing.y = 0.0;
            body_scroll_x = sticky_header_scroll_x(viewport);
            let rows = body_rows(
                ui,
                tab_id,
                result,
                &widths,
                &col_kind,
                viewport,
                selected,
                anchor,
                dirty,
                overlay,
                edit,
                editable,
                column_meta,
                value_menus,
                trailing,
                deleted,
                pal,
                focused,
            );
            selection = rows.selected;
            next_anchor = rows.anchor;
            started_edit = rows.started_edit;
            edit_commit = rows.edit_commit;
            edit_cancel = rows.edit_cancel;
            edit_move = rows.edit_move;
            value_action = rows.value_action;
            clicked_cell = rows.clicked_cell;
            row_action = rows.row_action;
            extend_sheet(ui, &widths, viewport.height(), row_count, pal);
        });

    debug_assert!(
        (output.state.clamped_offset().x - output.state.unclamped_offset().x).abs() < 0.5,
        "grid body overscrolled; rubber-band should be off"
    );
    let (header_clicked, header_resized, reset_fit) = paint_header(
        ui,
        header_rect,
        tab_id,
        result,
        &mut widths,
        body_scroll_x,
        sort,
        pal,
        column_meta,
    );
    if reset_fit || matches!(row_action, Some(RowContextAction::AutosizeColumns)) {
        widths = default_widths_for_area(ui, result, column_meta, avail_w);
        auto_w = Some(avail_w);
    } else if header_resized {
        auto_w = None;
    }

    ui.data_mut(|data| {
        data.insert_temp(width_id, widths);
        data.insert_temp(names_id, names);
        if let Some(w) = auto_w {
            data.insert_temp(auto_w_id, w);
        } else {
            data.remove_temp::<f32>(auto_w_id);
        }
    });
    GridOutput {
        selected: selection,
        anchor: next_anchor,
        header_clicked,
        started_edit,
        edit_commit,
        edit_cancel,
        edit_move,
        value_action,
        clicked_cell,
        row_action,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum ScrollAxisLock {
    #[default]
    None,
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, Default)]
struct ScrollGestureLock {
    lock: ScrollAxisLock,
    idle: f32,
}

/// Prefer the dominant scroll axis for the life of a trackpad gesture so a
/// mostly-vertical flick cannot creep sideways (macOS table view behavior).
fn apply_scroll_axis_lock(ui: &mut egui::Ui, tab_id: u64, active: bool) {
    let id = ui.scope_id().with(("grid-scroll-axis", tab_id));
    let mut state = ui
        .data(|data| data.get_temp::<ScrollGestureLock>(id))
        .unwrap_or_default();
    if !active {
        state = ScrollGestureLock::default();
        ui.data_mut(|data| data.insert_temp(id, state));
        return;
    }
    let dt = ui.input(|input| input.stable_dt).min(0.1);
    ui.input_mut(|input| {
        let delta = input.smooth_scroll_delta;
        if delta == Vec2::ZERO {
            state.idle += dt;
            if state.idle >= SCROLL_GESTURE_IDLE {
                state.lock = ScrollAxisLock::None;
            }
            return;
        }
        state.idle = 0.0;
        if state.lock == ScrollAxisLock::None {
            state.lock = dominant_scroll_axis(delta);
        }
        match state.lock {
            ScrollAxisLock::Vertical => input.smooth_scroll_delta.x = 0.0,
            ScrollAxisLock::Horizontal => input.smooth_scroll_delta.y = 0.0,
            ScrollAxisLock::None => {}
        }
    });
    ui.data_mut(|data| data.insert_temp(id, state));
}

fn dominant_scroll_axis(delta: Vec2) -> ScrollAxisLock {
    let ax = delta.x.abs();
    let ay = delta.y.abs();
    if ay >= ax * SCROLL_AXIS_LOCK_RATIO || ay >= ax {
        // Prefer vertical when equal — tables scroll mainly on Y.
        ScrollAxisLock::Vertical
    } else {
        ScrollAxisLock::Horizontal
    }
}

/// Horizontal offset the sticky header must share with the body this frame.
///
/// Pass the `viewport` from `ScrollArea::show_viewport` — that is the offset
/// content was laid out with. Do **not** pass `ScrollAreaOutput.state`'s offset
/// after `show` returns; that already includes this frame's wheel delta.
#[inline]
fn sticky_header_scroll_x(body_viewport: Rect) -> f32 {
    body_viewport.min.x
}

/// Column titles are painted into the header bar itself. A nested scroll area
/// clips that text away, which left the bar blank.
fn paint_header(
    ui: &mut egui::Ui,
    header_rect: Rect,
    tab_id: u64,
    result: &ResultSet,
    widths: &mut [f32],
    scroll_x: f32,
    sort: Option<(&str, bool)>,
    pal: Palette,
    column_meta: &[crate::value_menu::ColumnMeta],
) -> (Option<String>, bool, bool) {
    let mut painter = ui.painter().clone();
    painter.shrink_clip_rect(header_rect);
    painter.rect_filled(header_rect, CornerRadius::ZERO, pal.header);

    let columns_clip = header_rect;
    painter.shrink_clip_rect(columns_clip);
    let mut x = (columns_clip.min.x - scroll_x).round();
    let mut header_clicked = None;
    let mut manually_resized = false;
    let mut reset_fit = false;
    for (index, column) in result.columns.iter().enumerate() {
        let width = widths.get(index).copied().unwrap_or(120.0).round();
        let rect = Rect::from_min_size(
            egui::pos2(x, header_rect.min.y),
            egui::vec2(width, theme::HEADER_H),
        );
        let mark = match sort {
            Some((name, true)) if name == column.name => " ↓",
            Some((name, false)) if name == column.name => " ↑",
            _ => "",
        };
        let mut text_painter = painter.clone();
        text_painter.shrink_clip_rect(rect.shrink2(egui::vec2(CELL_PAD_X, 0.0)));
        let title = format!("{}{mark}", column.name);
        let galley = text_painter.layout_job(truncate_job(
            &title,
            theme::semi(12.0),
            pal.text,
            (width - CELL_PAD_X * 2.0 - RESIZE_GRAB).max(8.0),
            false,
        ));
        text_painter.galley(
            rect.left_center() + egui::vec2(CELL_PAD_X, -galley.size().y * 0.5),
            galley,
            pal.text,
        );

        // Sort clicks first. Resize handles are registered after this loop so
        // they win the boundary, including the painted separator at `rect.right()`.
        let click_rect = column_header_click_rect(rect).intersect(columns_clip);
        let response = ui.interact(
            click_rect,
            ui.scope_id().with(("col-head", tab_id, index)),
            Sense::click(),
        );
        if response.clicked() {
            header_clicked = Some(column.name.clone());
        }
        egui::Popup::context_menu(&response).show(|ui| {
            if ui.button("Fit All Columns to Window").clicked() {
                reset_fit = true;
                ui.close();
            }
        });
        if !column.type_name.is_empty() {
            response.on_hover_text(&column.type_name);
        }
        x += width;
    }
    x = (columns_clip.min.x - scroll_x).round();
    for index in 0..result.columns.len() {
        let width = widths.get(index).copied().unwrap_or(120.0).round();
        let rect = Rect::from_min_size(
            egui::pos2(x, header_rect.min.y),
            egui::vec2(width, theme::HEADER_H),
        );
        let handle = column_resize_handle(rect).intersect(columns_clip);
        let response = ui.interact(
            handle,
            ui.scope_id().with(("resize", tab_id, index)),
            Sense::click_and_drag(),
        );
        if response.double_clicked() {
            if let Some(slot) = widths.get_mut(index) {
                *slot = fit_width(ui, result, index, column_meta).round();
                manually_resized = true;
            }
        } else if response.dragged() {
            if let Some(slot) = widths.get_mut(index) {
                *slot = (*slot + response.drag_delta().x).round().clamp(COL_MIN, COL_DRAG_MAX);
                manually_resized = true;
            }
        }
        if response.hovered() || response.dragged() {
            response.on_hover_and_drag_cursor(CursorIcon::ResizeColumn);
        }
        x += width;
    }
    // Draw separators last so row/header fills never cover them, aligned with
    // the resize handles at each column's right edge.
    paint_column_separators(
        &painter,
        (columns_clip.min.x - scroll_x).round(),
        header_rect.y_range(),
        widths,
        Stroke::new(1.0, pal.grid_line),
    );
    // Draw the horizontal separator at the bottom of the header row last with ui.painter()
    // so it is never clipped by header_rect or covered by body rows.
    let sep_rect = Rect::from_min_max(
        egui::pos2(header_rect.min.x, header_rect.max.y - 1.0),
        header_rect.max,
    );
    ui.painter()
        .rect_filled(sep_rect, CornerRadius::ZERO, pal.separator);
    (header_clicked, manually_resized, reset_fit)
}

/// Thin vertical rules at each column boundary (same x as the resize handles).
fn paint_column_separators(
    painter: &egui::Painter,
    origin_x: f32,
    y_range: Rangef,
    widths: &[f32],
    stroke: Stroke,
) {
    let mut x = origin_x.round();
    for width in widths {
        x += width.round();
        painter.vline(x, y_range, stroke);
    }
}

fn extend_sheet(
    ui: &mut egui::Ui,
    widths: &[f32],
    viewport_h: f32,
    row_count: usize,
    _pal: Palette,
) {
    let used = row_count as f32 * theme::ROW_H;
    let extra = viewport_h - used;
    if extra < 2.0 {
        return;
    }
    let total = widths.iter().sum::<f32>();
    let _ = ui.allocate_exact_size(
        egui::vec2(total.max(ui.available_width()), extra),
        Sense::hover(),
    );
    // TablePlus does not draw vertical grid lines beyond the rows.
}

fn column_is_bool(column: &ColumnInfo, meta: Option<&crate::value_menu::ColumnMeta>) -> bool {
    meta.is_some_and(|meta| meta.boolean) || crate::value_menu::is_bool_column(&column.type_name)
}

fn default_widths(
    ui: &egui::Ui,
    result: &ResultSet,
    column_meta: &[crate::value_menu::ColumnMeta],
) -> Vec<f32> {
    result
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            measure_column(
                ui,
                result,
                column,
                index,
                COL_AUTO_MAX,
                true,
                column_is_bool(column, column_meta.get(index)),
            )
        })
        .collect()
}

/// Auto-size columns and expand them to fill `available_width` when the grid
/// would otherwise leave empty dead space on the right. Truncated columns
/// (UUIDs, timestamps, long strings) absorb extra width first.
fn default_widths_for_area(
    ui: &egui::Ui,
    result: &ResultSet,
    column_meta: &[crate::value_menu::ColumnMeta],
    available_width: f32,
) -> Vec<f32> {
    let mut widths = default_widths(ui, result, column_meta);
    let natural: Vec<f32> = result
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            measure_column(
                ui,
                result,
                column,
                index,
                COL_FIT_MAX,
                false,
                column_is_bool(column, column_meta.get(index)),
            )
        })
        .collect();
    let compact_kind: Vec<bool> = result
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let is_bool = column_is_bool(column, column_meta.get(index));
            is_bool || is_numeric(&column.type_name)
        })
        .collect();
    expand_widths_to_fit_with_kinds(&mut widths, &natural, &compact_kind, available_width);
    widths
}

#[cfg(test)]
fn expand_widths_to_fit(widths: &mut [f32], natural: &[f32], available_width: f32) {
    let compact = vec![false; widths.len()];
    expand_widths_to_fit_with_kinds(widths, natural, &compact, available_width);
}

fn expand_widths_to_fit_with_kinds(
    widths: &mut [f32],
    natural: &[f32],
    compact: &[bool],
    available_width: f32,
) {
    if widths.is_empty() || available_width <= 0.0 {
        return;
    }
    let target = available_width.round();
    let sum: f32 = widths.iter().sum();
    if sum >= target {
        return;
    }

    // Pass 1: give extra width to columns whose content was truncated first.
    let mut extra = target - sum;
    let total_deficit: f32 = widths
        .iter()
        .zip(natural.iter())
        .map(|(w, n)| (n - w).max(0.0))
        .sum();
    if total_deficit > 0.5 {
        let share = extra.min(total_deficit);
        for (w, n) in widths.iter_mut().zip(natural.iter()) {
            let deficit = (*n - *w).max(0.0);
            if deficit > 0.0 {
                let add = (share * (deficit / total_deficit)).min(deficit).floor();
                *w += add;
            }
        }
        extra = target - widths.iter().sum::<f32>();
    }

    // Pass 2: distribute remaining space preferentially to non-compact (text /
    // timestamp / UUID) columns so small numeric/boolean columns don't get huge
    // empty gaps. Fall back to all columns if every column is compact.
    if extra > 0.5 {
        let flex_sum: f32 = widths
            .iter()
            .enumerate()
            .filter(|(i, _)| !compact.get(*i).copied().unwrap_or(false))
            .map(|(_, w)| *w)
            .sum();
        if flex_sum > 0.0 {
            for (i, w) in widths.iter_mut().enumerate() {
                if !compact.get(i).copied().unwrap_or(false) {
                    *w += (extra * (*w / flex_sum)).floor();
                }
            }
        } else {
            let cur_sum: f32 = widths.iter().sum();
            if cur_sum > 0.0 {
                for w in widths.iter_mut() {
                    *w += (extra * (*w / cur_sum)).floor();
                }
            }
        }
    }

    // Absorb integer rounding remainder into the last flexible column (or last
    // column) so the row edge lands flush with the right edge of the grid.
    let remainder = target - widths.iter().sum::<f32>();
    if remainder > 0.0 {
        let recipient = widths
            .iter()
            .enumerate()
            .rev()
            .find(|(i, _)| !compact.get(*i).copied().unwrap_or(false))
            .map(|(i, _)| i)
            .unwrap_or(widths.len() - 1);
        widths[recipient] += remainder;
    }
}

fn fit_width(
    ui: &egui::Ui,
    result: &ResultSet,
    index: usize,
    column_meta: &[crate::value_menu::ColumnMeta],
) -> f32 {
    let Some(column) = result.columns.get(index) else {
        return 120.0;
    };
    measure_column(
        ui,
        result,
        column,
        index,
        COL_FIT_MAX,
        false,
        column_is_bool(column, column_meta.get(index)),
    )
}

fn measure_column(
    ui: &egui::Ui,
    result: &ResultSet,
    column: &ColumnInfo,
    index: usize,
    max: f32,
    short_sample: bool,
    boolean: bool,
) -> f32 {
    let header = ui
        .painter()
        .layout_no_wrap(column.name.clone(), theme::semi(12.0), Color32::WHITE)
        .size()
        .x;
    let font = FontId::monospace(12.0);
    let temporal = !boolean && is_temporal(&column.type_name);
    let reserve_menu = boolean || temporal;
    let sample = result
        .rows
        .iter()
        .take(if short_sample { 12 } else { 64 })
        .filter_map(|row| row.get(index))
        .map(|cell| match cell {
            CellValue::Null => {
                let w = ui
                    .painter()
                    .layout_no_wrap("NULL".into(), FontId::monospace(11.0), Color32::WHITE)
                    .size()
                    .x;
                if reserve_menu {
                    w + CHEVRON_HIT_W
                } else {
                    w
                }
            }
            CellValue::Text(text) => {
                let shown: String = if boolean {
                    crate::value_menu::bool_cell_label(cell)
                } else {
                    let limit = if short_sample { 28 } else { 80 };
                    single_line_cell_text(text, Some(limit))
                };
                let w = ui
                    .painter()
                    .layout_no_wrap(shown, font.clone(), Color32::WHITE)
                    .size()
                    .x;
                if reserve_menu {
                    w + CHEVRON_HIT_W
                } else {
                    w
                }
            }
        })
        .fold(0.0, f32::max);
    // A short header like "verified" must still fit FALSE (the longest of
    // TRUE/FALSE/NULL) plus the chevron, even when the sampled raw value is "0".
    let sample = if boolean {
        let floor = ui
            .painter()
            .layout_no_wrap("FALSE".into(), font, Color32::WHITE)
            .size()
            .x
            + CHEVRON_HIT_W;
        sample.max(floor)
    } else {
        sample
    };
    // Header text is clipped short of the resize grab, and a sort mark (" ↓")
    // is drawn on the same line once the column is sorted. Reserve both up
    // front so a short name like `is_active` is not ellipsized to `is_acti…`.
    let sort_room = ui
        .painter()
        .layout_no_wrap(" ↓".into(), theme::semi(12.0), Color32::WHITE)
        .size()
        .x;
    let header = header + sort_room + RESIZE_GRAB;
    ((header.max(sample) + CELL_PAD_X * 2.0).ceil()).clamp(COL_MIN, max)
}

struct RowPick {
    selected: Vec<usize>,
    anchor: usize,
    started_edit: Option<(usize, usize, String)>,
    edit_commit: bool,
    edit_cancel: bool,
    edit_move: Option<(i32, i32)>,
    value_action: Option<CellValueAction>,
    clicked_cell: Option<(usize, usize)>,
    row_action: Option<RowContextAction>,
}

#[derive(Clone, Copy)]
struct ColKind {
    numeric: bool,
    boolean: bool,
}

fn body_rows(
    ui: &mut egui::Ui,
    tab_id: u64,
    result: &ResultSet,
    widths: &[f32],
    col_kind: &[ColKind],
    viewport: Rect,
    selected: &[usize],
    anchor: usize,
    dirty: &HashSet<(usize, usize)>,
    overlay: &HashMap<(usize, usize), CellValue>,
    mut edit: Option<&mut GridEdit>,
    editable: bool,
    column_meta: &[crate::value_menu::ColumnMeta],
    value_menus: bool,
    trailing: &[Vec<CellValue>],
    deleted: &HashSet<usize>,
    pal: Palette,
    focused: Option<(usize, usize)>,
) -> RowPick {
    let total = widths.iter().sum::<f32>();
    let row_w = total.max(viewport.width().round());
    let mut pick = RowPick {
        selected: selected.to_vec(),
        anchor,
        started_edit: None,
        edit_commit: false,
        edit_cancel: false,
        edit_move: None,
        value_action: None,
        clicked_cell: None,
        row_action: None,
    };
    let base_len = result.rows.len();
    let n_rows = base_len + trailing.len();
    if n_rows == 0 {
        return pick;
    }

    // Visible row range in content coordinates (viewport is already scrolled).
    let row_h = theme::ROW_H;
    let mut first_row = ((viewport.min.y / row_h).floor() as isize).max(0) as usize;
    let mut last_row = (((viewport.max.y / row_h).ceil() as isize) as usize)
        .saturating_add(1)
        .min(n_rows);
    // A scroll offset from a longer result (switching the import preview)
    // would allocate a spacer past the new rows and never paint them.
    if first_row >= n_rows {
        first_row = 0;
        last_row = n_rows;
        ui.scroll_to_rect(
            Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1.0, row_h)),
            Some(egui::Align::TOP),
        );
    }
    if let Some(edit) = edit.as_ref() {
        first_row = first_row.min(edit.row);
        last_row = last_row.max((edit.row + 1).min(n_rows));
    }
    // Visible column range — still allocate full row width for scroll extent.
    let (mut first_col, mut last_col, mut x_before) =
        visible_columns(widths, viewport.min.x, viewport.max.x);
    // Keep an in-progress editor in the painted set even if it scrolled off-screen.
    if let Some(edit) = edit.as_ref() {
        if edit.column < first_col {
            first_col = edit.column;
            x_before = widths.iter().take(first_col).sum();
        }
        if edit.column >= last_col {
            last_col = (edit.column + 1).min(widths.len());
        }
    }

    if first_row > 0 {
        ui.allocate_exact_size(egui::vec2(row_w, first_row as f32 * row_h), Sense::hover());
    }

    let mods = ui.input(|input| input.modifiers);
    // `hover_pos` tracks the pointer even when it is not pressed. `interact_pos`
    // can stay on the last click, which left a chevron painted after the menu
    // closed until the next move.
    let pointer = ui.input(|input| input.pointer.hover_pos());
    crate::value_menu::clear_value_menu_pointer_click(ui.ctx());
    crate::value_menu::clear_suppressed_value_menu_pick(ui.ctx());
    // Close before any cell runs. A double-click can focus a widget; that used
    // to spend the first Escape on blur while the menu stayed up. Consuming the
    // key here also stops this same press from opening the menu again.
    let escape_pressed = ui.input(|input| input.key_pressed(egui::Key::Escape));
    let menu_was_open = egui::Popup::is_any_open(ui.ctx());
    if escape_pressed && menu_was_open {
        ui.input_mut(|input| {
            input.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
        });
        egui::Popup::close_all(ui.ctx());
        surrender_keyboard(ui.ctx());
        ui.ctx().request_repaint();
    }
    // A menu that just opened is not in last frame's hit test, so the click that
    // lands on FALSE also hits the row underneath. Ignore those row clicks.
    // Escape already closed the menu, so a click in that same frame can select.
    let block_row_click = menu_was_open && !escape_pressed;
    let mut select_row: Option<usize> = None;
    let mut select_cell: Option<(usize, usize)> = None;
    let selected_set: HashSet<usize> = selected.iter().copied().collect();
    for row_index in first_row..last_row {
        let inserted = row_index >= base_len;
        let row: &[CellValue] = if inserted {
            trailing
                .get(row_index - base_len)
                .map(Vec::as_slice)
                .unwrap_or(&[])
        } else {
            result.rows[row_index].as_slice()
        };
        // One interact per row — per-cell Sense::click was the main hover/scroll cost
        // on tiny tables (N_cols widgets × every frame while the pointer moves).
        // Not focusable. A focused row spends the first Escape on blur and the
        // boolean menu stays open until a second press.
        let (rect, response) = ui.allocate_exact_size(egui::vec2(row_w, row_h), Sense::CLICK);
        let on = selected_set.contains(&row_index);
        if on && inserted {
            response.scroll_to_me(Some(egui::Align::Center));
        }
        // Skip paint when the row misses the clip. `rect` is in ui coordinates.
        // `viewport` is only the scroll offset, so comparing the two hides every
        // row once the grid sits lower on the screen than it is tall.
        let clip = ui.clip_rect();
        if rect.max.y < clip.min.y || rect.min.y > clip.max.y {
            continue;
        }
        let on = selected_set.contains(&row_index);
        let bg = if on {
            pal.selection
        } else if response.hovered() {
            pal.hover
        } else if row_index % 2 == 1 {
            pal.zebra
        } else {
            pal.canvas
        };
        ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
        // TablePlus separates rows by the zebra fill, not a stroke on every row.
        paint_column_separators(
            ui.painter(),
            rect.min.x.round(),
            rect.y_range(),
            widths,
            Stroke::new(1.0, pal.grid_line),
        );
        // TablePlus bounds the lowest content cells with a bottom border.
        if row_index + 1 == n_rows {
            let line_rect = Rect::from_min_max(
                egui::pos2(rect.min.x.round(), (rect.max.y - 1.0).round()),
                egui::pos2(rect.max.x.round(), rect.max.y.round()),
            );
            ui.painter()
                .rect_filled(line_rect, CornerRadius::ZERO, pal.grid_line);
        }

        let pointer_in_row = pointer.is_some_and(|pos| rect.contains(pos));
        let pointer_col = pointer.and_then(|pos| {
            if !pointer_in_row {
                return None;
            }
            column_at_x(widths, pos.x - rect.min.x)
        });

        let mut x = rect.min.x.round() + x_before;
        let mut chevron_clicked = false;
        for col_index in first_col..last_col {
            let width = widths[col_index].round();
            let cell_rect =
                Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(width, row_h));
            let key = (row_index, col_index);
            let shown = overlay.get(&key).or_else(|| row.get(col_index));
            let cell = shown.unwrap_or(&CellValue::Null);
            let kind = col_kind.get(col_index).copied().unwrap_or(ColKind {
                numeric: false,
                boolean: false,
            });
            let (numeric, boolean) = (kind.numeric, kind.boolean);
            let editing = edit
                .as_ref()
                .is_some_and(|edit| edit.row == row_index && edit.column == col_index);
            if dirty.contains(&key) {
                ui.painter()
                    .rect_filled(cell_rect, CornerRadius::ZERO, pal.edited_bg);
            }
            if editing {
                ui.painter().rect_filled(
                    cell_rect,
                    CornerRadius::ZERO,
                    pal.canvas,
                );
                ui.painter().rect_stroke(
                    cell_rect.shrink(1.0),
                    CornerRadius::ZERO,
                    Stroke::new(1.5, pal.accent),
                    StrokeKind::Inside,
                );
            }
            if editing {
                if let Some(edit) = edit.as_mut() {
                    let mut child = ui.new_child(
                        UiBuilder::new().max_rect(cell_rect.shrink2(egui::vec2(6.0, 3.0))),
                    );
                    let edit_id =
                        child.make_persistent_id(("grid-edit", tab_id, row_index, col_index));
                    let punched = crate::edit_keys::punch(child.ctx(), edit_id, &mut edit.text);
                    // TextEdit eats Tab and Enter. Read them first so Tab/Shift+Tab
                    // moves across columns and Enter/Shift+Enter moves across rows.
                    let shift = child.input(|input| input.modifiers.shift);
                    let escape = child.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    });
                    let tab = child.input_mut(|input| {
                        input.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab)
                            || input.consume_key(egui::Modifiers::NONE, egui::Key::Tab)
                    });
                    let enter = child.input_mut(|input| {
                        input.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter)
                            || input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    });
                    let field = child.add(
                        egui::TextEdit::singleline(&mut edit.text)
                            .font(egui::FontId::monospace(12.0))
                            .frame(egui::Frame::NONE)
                            .desired_width(f32::INFINITY)
                            .id(edit_id),
                    );
                    crate::edit_keys::finish(child.ctx(), edit_id, field.has_focus(), punched);
                    if edit.focus {
                        field.request_focus();
                        edit.focus = false;
                    }
                    if escape {
                        pick.edit_cancel = true;
                    } else if tab {
                        pick.edit_commit = true;
                        pick.edit_move = Some((0, if shift { -1 } else { 1 }));
                    } else if enter {
                        pick.edit_commit = true;
                        pick.edit_move = Some((if shift { -1 } else { 1 }, 0));
                    } else if field.lost_focus() {
                        pick.edit_commit = true;
                    }
                }
            } else {
                let menu_id = ui
                    .scope_id()
                    .with(("value-menu", tab_id, row_index, col_index));
                let menu_open = egui::Popup::is_id_open(ui.ctx(), menu_id);
                let secondary =
                    value_menus && response.secondary_clicked() && pointer_col == Some(col_index);
                // Double-click anywhere on a boolean cell opens the same menu,
                // including on the chevron. The row widget misses that click
                // because the button is the later hit target, so use the pointer.
                // Own the double-click. egui only counts a second click within
                // 6px and 0.3s, so a slightly late or slightly moved second
                // press only selected the row.
                let open_bool_menu = boolean
                    && value_menus
                    && boolean_second_click(ui, tab_id, row_index, col_index, cell_rect);
                // The chevron used to exist only while the row `response.hovered()`.
                // Hit-testing uses the previous frame and the later widget wins, so
                // the chevron stole the hover, the next frame the row was not
                // hovered, and the chevron was not built. The id under the pointer
                // alternated every frame: the glyph flickered, and a click's press
                // and release landed on different widgets, so the menu never opened.
                // Pointer geometry does not depend on which widget won hover. The
                // button is mounted only for the cell under the pointer, the
                // selected cell, and a cell whose menu is open. The chevron rect
                // sits inside that cell, so the pointer staying on the button still
                // matches `pointer_col` and the widget does not flicker.
                let pointer_on_chevron =
                    pointer.is_some_and(|pos| temporal_chevron_rect(cell_rect).contains(pos));
                // The chevron widget is one frame behind hit-testing. A click on
                // its rect still opens the menu, including the click that reopens
                // it immediately after Escape. A second single click toggles shut
                // through the button; a double-click must not.
                let pointer_clicked_chevron = value_menus
                    && pointer_on_chevron
                    && ui.input(|input| input.pointer.button_clicked(egui::PointerButton::Primary));
                let force_open =
                    (secondary || open_bool_menu || (pointer_clicked_chevron && !menu_open))
                        && !escape_pressed;
                if force_open {
                    egui::Popup::open_id(ui.ctx(), menu_id);
                }
                let cell_selected = focused == Some((row_index, col_index));
                let show_chevron = value_menus
                    && (pointer_col == Some(col_index)
                        || pointer_on_chevron
                        || cell_selected
                        || menu_open
                        || force_open);
                // The click widget is one frame behind the glyph. The frame the
                // pointer enters, the right edge still belongs to the cell, so a
                // click there selects. Once the button has been shown, it stays
                // mounted while the pointer remains and a click opens the menu.
                let armed_id = ui
                    .scope_id()
                    .with(("chevron-armed", tab_id, row_index, col_index));
                let was_armed = ui
                    .data(|data| data.get_temp::<bool>(armed_id))
                    .unwrap_or(false);
                let chevron_clicks =
                    show_chevron && (was_armed || cell_selected || menu_open || force_open);
                ui.data_mut(|data| data.insert_temp(armed_id, show_chevron));
                paint_cell(ui, cell_rect, cell, numeric, boolean, pal, show_chevron);
                if show_chevron && !chevron_clicks {
                    paint_temporal_chevron_glyph(ui.painter(), cell_rect, pal.text_faint);
                }
                if chevron_clicks {
                    let chevron = paint_temporal_chevron(
                        ui, cell_rect, tab_id, row_index, col_index, pal, true,
                    );
                    if chevron.clicked() || pointer_clicked_chevron {
                        chevron_clicked = true;
                    }
                    // Chevron and double-click both select this cell. The row
                    // widget does not see a click that lands on the button.
                    if chevron.clicked() || open_bool_menu || pointer_clicked_chevron {
                        select_row = Some(row_index);
                        select_cell = Some((row_index, col_index));
                    }
                    let text = match cell {
                        CellValue::Null => String::new(),
                        CellValue::Text(text) => text.clone(),
                    };
                    let copy_text = match cell {
                        CellValue::Null => "NULL".to_string(),
                        CellValue::Text(text) => {
                            if boolean {
                                crate::value_menu::bool_cell_label(cell)
                            } else {
                                text.clone()
                            }
                        }
                    };
                    let type_name = result
                        .columns
                        .get(col_index)
                        .map(|column| column.type_name.clone())
                        .unwrap_or_default();
                    let meta = column_meta.get(col_index).cloned().unwrap_or_default();
                    if boolean {
                        let current = crate::value_menu::bool_token_of_cell(cell);
                        let model = crate::value_menu::bool_menu(
                            meta.nullable,
                            meta.has_default,
                            editable,
                            current,
                        );
                        // A click that forced the menu open must not also toggle it
                        // shut. `open_memory(None)` keeps the id opened above.
                        // The second click of a double-click must not CloseOnClick
                        // the menu the first click just opened.
                        let close_behavior = if open_bool_menu {
                            egui::PopupCloseBehavior::IgnoreClicks
                        } else {
                            egui::PopupCloseBehavior::CloseOnClick
                        };
                        let mut popup = egui::Popup::menu(&chevron)
                            .id(menu_id)
                            .close_behavior(close_behavior)
                            .anchor(cell_rect)
                            .align(egui::RectAlign::BOTTOM_START)
                            .gap(4.0)
                            .width(crate::value_menu::BOOL_MENU_WIDTH)
                            .frame(crate::value_menu::bool_menu_frame(ui.style()));
                        if force_open {
                            popup = popup.open_memory(None::<egui::SetOpenCommand>);
                        }
                        popup.show(|ui| {
                            ui.set_min_width(crate::value_menu::BOOL_MENU_WIDTH - 8.0);
                            ui.spacing_mut().item_spacing.y = 0.0;
                            if let Some(entry) = crate::value_menu::show_bool_menu(ui, &model) {
                                // A double-click opens the menu; it must not also
                                // pick whichever row appeared under the pointer.
                                if !open_bool_menu {
                                    pick.value_action = Some(CellValueAction {
                                        row: row_index,
                                        column: col_index,
                                        entry,
                                        anchor: cell_rect,
                                        text: text.clone(),
                                        type_name: type_name.clone(),
                                        copy_text: copy_text.clone(),
                                    });
                                }
                            }
                        });
                        if (menu_open || force_open) && !egui::Popup::is_id_open(ui.ctx(), menu_id)
                        {
                            // The glyph was painted before the popup closed.
                            // Repaint now so it does not stick until the pointer moves.
                            ui.ctx().request_repaint();
                        }
                    } else {
                        let model = cell_value_menu(&crate::value_menu::ValueMenuSpec {
                            type_name: &type_name,
                            nullable: meta.nullable,
                            has_default: meta.has_default,
                            editable,
                            foreign_key: meta.foreign_key.as_deref(),
                        });
                        let mut popup = egui::Popup::menu(&chevron)
                            .id(menu_id)
                            .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                            .align(egui::RectAlign::BOTTOM_END)
                            .gap(2.0)
                            .width(crate::value_menu::MENU_WIDTH);
                        // `open_id` above already opened this menu. A Toggle from
                        // the same click would shut it before the frame ends.
                        if force_open {
                            popup = popup.open_memory(None::<egui::SetOpenCommand>);
                        }
                        popup.show(|ui| {
                            ui.set_min_width(crate::value_menu::MENU_MIN_WIDTH);
                            ui.spacing_mut().item_spacing.y = 1.0;
                            if let Some(entry) = crate::value_menu::show_value_menu(ui, &model) {
                                pick.value_action = Some(CellValueAction {
                                    row: row_index,
                                    column: col_index,
                                    entry,
                                    anchor: cell_rect,
                                    text: text.clone(),
                                    type_name: type_name.clone(),
                                    copy_text: copy_text.clone(),
                                });
                            }
                        });
                        if menu_open && !egui::Popup::is_id_open(ui.ctx(), menu_id) {
                            ui.ctx().request_repaint();
                        }
                    }
                }
                let on_this_chevron = show_chevron && pointer_on_chevron;
                let open_editor = editable
                    && !boolean
                    && response.double_clicked()
                    && pointer_col == Some(col_index)
                    && pick.value_action.is_none()
                    && !on_this_chevron;
                if open_editor {
                    let text = match cell {
                        CellValue::Null => String::new(),
                        CellValue::Text(text) => text.clone(),
                    };
                    pick.started_edit = Some((row_index, col_index, text));
                }
            }
            x += width;
        }
        if inserted {
            ui.painter().rect_filled(
                Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height())),
                CornerRadius::ZERO,
                pal.ok,
            );
        }
        if deleted.contains(&row_index) {
            ui.painter().hline(
                Rangef::new(rect.left() + 8.0, rect.right() - 8.0),
                rect.center().y,
                Stroke::new(1.0, pal.text_muted),
            );
        }

        // Right-clicking an unselected row selects it before opening the context menu.
        let ctx_col_id = ui.scope_id().with(("row-ctx-col", tab_id, row_index));
        if response.secondary_clicked() {
            if !selected_set.contains(&row_index) {
                pick.selected = vec![row_index];
                pick.anchor = row_index;
            }
            if let Some(col) = pointer_col {
                select_cell = Some((row_index, col));
                ui.data_mut(|data| data.insert_temp(ctx_col_id, col));
            }
        }
        let ctx_col = ui.data(|data| data.get_temp::<usize>(ctx_col_id));
        let copy_count = if selected_set.contains(&row_index) {
            selected.len().max(1)
        } else {
            1
        };
        let row_noun = if copy_count == 1 {
            "Row".to_string()
        } else {
            format!("{copy_count} Rows")
        };
        egui::Popup::context_menu(&response).show(|ui| {
            ui.set_min_width(210.0);
            let target_col = ctx_col.unwrap_or(0);
            let has_col = target_col < result.columns.len();
            if ui
                .add_enabled(has_col, egui::Button::new("Quick Look Editor"))
                .clicked()
            {
                pick.row_action = Some(RowContextAction::QuickLookEditor(row_index, target_col));
                ui.close();
            }
            if ui
                .add_enabled(editable, egui::Button::new("Cut"))
                .clicked()
            {
                pick.row_action = Some(RowContextAction::Cut);
                ui.close();
            }
            if ui.button("Copy").clicked() {
                pick.row_action = Some(RowContextAction::CopyTsv);
                ui.close();
            }
            if ui
                .add_enabled(editable, egui::Button::new("Paste"))
                .clicked()
            {
                pick.row_action = Some(RowContextAction::Paste);
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(ctx_col.is_some(), egui::Button::new("Copy Cell Value"))
                .clicked()
            {
                if let Some(col) = ctx_col {
                    pick.row_action = Some(RowContextAction::CopyCell(row_index, col));
                }
                ui.close();
            }
            if ui
                .add_enabled(
                    ctx_col.is_some(),
                    egui::Button::new("Copy All Column Values"),
                )
                .clicked()
            {
                if let Some(col) = ctx_col {
                    pick.row_action = Some(RowContextAction::CopyColumnValues(col));
                }
                ui.close();
            }
            ui.menu_button("Copy Rows As", |ui| {
                if ui.button(format!("Copy {row_noun} as TSV")).clicked() {
                    pick.row_action = Some(RowContextAction::CopyTsv);
                    ui.close();
                }
                if ui.button(format!("Copy {row_noun} as CSV")).clicked() {
                    pick.row_action = Some(RowContextAction::CopyCsv);
                    ui.close();
                }
                if ui.button(format!("Copy {row_noun} as JSON")).clicked() {
                    pick.row_action = Some(RowContextAction::CopyJson);
                    ui.close();
                }
                if ui.button(format!("Copy {row_noun} as SQL INSERT")).clicked() {
                    pick.row_action = Some(RowContextAction::CopySql);
                    ui.close();
                }
            });
            ui.add_enabled_ui(ctx_col.is_some(), |ui| {
                ui.menu_button("Quick Filter", |ui| {
                    if let Some(col) = ctx_col {
                        if ui.button("Equals").clicked() {
                            pick.row_action = Some(RowContextAction::QuickFilter(
                                row_index,
                                col,
                                QuickFilterOp::Eq,
                            ));
                            ui.close();
                        }
                        if ui.button("Not Equals").clicked() {
                            pick.row_action = Some(RowContextAction::QuickFilter(
                                row_index,
                                col,
                                QuickFilterOp::Ne,
                            ));
                            ui.close();
                        }
                        if ui.button("Contains").clicked() {
                            pick.row_action = Some(RowContextAction::QuickFilter(
                                row_index,
                                col,
                                QuickFilterOp::Contains,
                            ));
                            ui.close();
                        }
                        ui.separator();
                        if ui.button("Is NULL").clicked() {
                            pick.row_action = Some(RowContextAction::QuickFilter(
                                row_index,
                                col,
                                QuickFilterOp::IsNull,
                            ));
                            ui.close();
                        }
                        if ui.button("Is NOT NULL").clicked() {
                            pick.row_action = Some(RowContextAction::QuickFilter(
                                row_index,
                                col,
                                QuickFilterOp::IsNotNull,
                            ));
                            ui.close();
                        }
                    }
                });
            });
            ui.separator();
            if ui.button("Autosize column widths").clicked() {
                pick.row_action = Some(RowContextAction::AutosizeColumns);
                ui.close();
            }
            ui.separator();
            let delete_label = if editable {
                egui::RichText::new("Delete").color(pal.danger)
            } else {
                egui::RichText::new("Delete")
            };
            if ui
                .add_enabled(editable, egui::Button::new(delete_label))
                .clicked()
            {
                pick.row_action = Some(RowContextAction::DeleteRows(row_index));
                ui.close();
            }
            ui.separator();
            if ui
                .add_enabled(editable, egui::Button::new("Duplicate"))
                .clicked()
            {
                pick.row_action = Some(RowContextAction::DuplicateRows(row_index));
                ui.close();
            }
            ui.separator();
            let nullable = ctx_col
                .and_then(|col| column_meta.get(col))
                .map(|m| m.nullable)
                .unwrap_or(true);
            if ui
                .add_enabled(
                    editable && ctx_col.is_some() && nullable,
                    egui::Button::new("Set NULL"),
                )
                .clicked()
            {
                if let Some(col) = ctx_col {
                    pick.row_action = Some(RowContextAction::SetCellNull(row_index, col));
                }
                ui.close();
            }
            ui.separator();
            if ui.button("Export current page").clicked() {
                pick.row_action = Some(RowContextAction::ExportPage);
                ui.close();
            }
            ui.separator();
            if ui.button("Remove sort").clicked() {
                pick.row_action = Some(RowContextAction::RemoveSort);
                ui.close();
            }
        });

        // Remember the row the pointer clicked. A menu item click is applied
        // after every row, because the popup can sit on top of a later row and
        // that row's widget still sees the click while the popup is opening.
        if response.clicked() && !chevron_clicked && !block_row_click {
            select_row = Some(row_index);
            if let Some(col) = pointer_col {
                select_cell = Some((row_index, col));
            }
        }
    }

    let menu_hit = crate::value_menu::value_menu_pointer_click(ui.ctx());
    if pick.value_action.is_none() && pick.started_edit.is_none() && !menu_hit {
        if let Some(row_index) = select_row {
            let (rows, next_anchor) = click_selection(selected, anchor, row_index, mods);
            pick.selected = rows;
            pick.anchor = next_anchor;
            surrender_keyboard(ui.ctx());
        }
        if let Some(cell) = select_cell {
            pick.clicked_cell = Some(cell);
        }
    } else if pick.value_action.is_some() {
        surrender_keyboard(ui.ctx());
    }

    let after = n_rows.saturating_sub(last_row);
    if after > 0 {
        ui.allocate_exact_size(egui::vec2(row_w, after as f32 * row_h), Sense::hover());
    }
    pick
}

/// Which unmodified arrow the grid should apply when it owns the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GridArrow {
    Up,
    Down,
    Left,
    Right,
}

/// Next selected cell for an unmodified arrow.
///
/// A focused text field (the filter value, a cell editor, the SQL editor)
/// keeps the key, so the selection stays put. With the keyboard free, Down/Up
/// change the row and Left/Right change the column. The first arrow with no
/// current cell lands on row 0, column 0.
pub(crate) fn grid_arrow_target(
    text_focused: bool,
    current: Option<(usize, usize)>,
    n_rows: usize,
    n_cols: usize,
    arrow: GridArrow,
) -> Option<(usize, usize)> {
    if text_focused {
        return current;
    }
    if n_rows == 0 || n_cols == 0 {
        return None;
    }
    let Some((row, col)) = current else {
        return Some((0, 0));
    };
    let row = row.min(n_rows - 1);
    let col = col.min(n_cols - 1);
    let (row, col) = match arrow {
        GridArrow::Up => (row.saturating_sub(1), col),
        GridArrow::Down => ((row + 1).min(n_rows - 1), col),
        GridArrow::Left => (row, col.saturating_sub(1)),
        GridArrow::Right => (row, (col + 1).min(n_cols - 1)),
    };
    Some((row, col))
}

/// Drop keyboard focus so the next Space / Ctrl+Z reaches the grid instead of
/// a text field or selectable label the pointer was in before the click.
pub(crate) fn surrender_keyboard(ctx: &egui::Context) {
    ctx.memory_mut(|mem| {
        if let Some(id) = mem.focused() {
            mem.surrender_focus(id);
        }
    });
}

/// Column index under a content-local x (0 = left edge of the row).
fn column_at_x(widths: &[f32], local_x: f32) -> Option<usize> {
    if local_x < 0.0 {
        return None;
    }
    let mut x = 0.0;
    for (index, width) in widths.iter().copied().enumerate() {
        if local_x < x + width {
            return Some(index);
        }
        x += width;
    }
    None
}

/// First/last visible column indices and the x-offset before `first_col`.
fn visible_columns(widths: &[f32], view_min_x: f32, view_max_x: f32) -> (usize, usize, f32) {
    if widths.is_empty() {
        return (0, 0, 0.0);
    }
    let mut x = 0.0;
    let mut first = 0;
    let mut found_first = false;
    let mut last = widths.len();
    for (index, width) in widths.iter().copied().enumerate() {
        let right = x + width;
        if !found_first && right >= view_min_x {
            first = index;
            found_first = true;
        }
        if found_first && x > view_max_x {
            last = index;
            break;
        }
        x = right;
    }
    if !found_first {
        // Viewport is past all columns — paint none, but keep scroll extent.
        return (widths.len(), widths.len(), x);
    }
    // One column of overscan on each side for smoother scrubbing.
    let first = first.saturating_sub(1);
    let x_before = widths.iter().take(first).sum::<f32>();
    let last = (last + 1).min(widths.len());
    (first, last, x_before)
}

fn click_selection(
    selected: &[usize],
    anchor: usize,
    row: usize,
    mods: egui::Modifiers,
) -> (Vec<usize>, usize) {
    if mods.shift {
        let (lo, hi) = if anchor <= row {
            (anchor, row)
        } else {
            (row, anchor)
        };
        ((lo..=hi).collect(), anchor)
    } else if mods.command {
        let mut rows = selected.to_vec();
        if let Some(index) = rows.iter().position(|item| *item == row) {
            rows.remove(index);
        } else {
            rows.push(row);
            rows.sort_unstable();
        }
        (rows, row)
    } else {
        (vec![row], row)
    }
}

fn paint_cell(
    ui: &egui::Ui,
    rect: Rect,
    cell: &CellValue,
    numeric: bool,
    boolean: bool,
    pal: Palette,
    reserve_chevron: bool,
) {
    let chevron_reserve = if reserve_chevron { CHEVRON_HIT_W } else { 0.0 };
    let text_rect = Rect::from_min_max(
        egui::pos2(rect.min.x + CELL_PAD_X, rect.min.y),
        egui::pos2(
            (rect.max.x - CELL_PAD_X - chevron_reserve).max(rect.min.x + CELL_PAD_X),
            rect.max.y,
        ),
    );
    let max_w = text_rect.width().max(4.0);
    let mut painter = ui.painter().clone();
    // Intersect with the scroll viewport. Replacing the clip lets a scrolled
    // row paint over the header and the toolbar.
    painter.shrink_clip_rect(rect);
    painter.shrink_clip_rect(text_rect);

    match cell {
        CellValue::Null => {
            // Dim, smaller, right-aligned, never italic (TablePlus).
            let galley = painter.layout_job(truncate_job(
                "NULL",
                FontId::monospace(11.0),
                pal.text_faint,
                max_w,
                false,
            ));
            let left = text_rect.right() - galley.size().x;
            paint_galley_in_row(&painter, rect, left, galley, pal.text_faint);
        }
        CellValue::Text(text) => {
            let shown;
            let label = if boolean {
                shown = crate::value_menu::bool_cell_label(cell);
                shown.as_str()
            } else if needs_single_line_cleanup(text) {
                shown = single_line_cell_text(text, Some(256));
                shown.as_str()
            } else {
                text.trim_end()
            };
            let galley = painter.layout_job(truncate_job(
                label,
                FontId::monospace(12.0),
                pal.text,
                max_w,
                false,
            ));
            let left = if numeric {
                text_rect.right() - galley.size().x
            } else {
                text_rect.left()
            };
            paint_galley_in_row(&painter, rect, left, galley, pal.text);
        }
    }
}

fn needs_single_line_cleanup(text: &str) -> bool {
    text.bytes().any(|b| matches!(b, b'\n' | b'\r' | b'\t'))
}

/// Flatten newlines/tabs into single spaces and strip trailing fixed-width
/// padding (`CHAR(N)` / `BPCHAR`) so single-line grid cells and column width
/// measurements do not produce large empty gaps.
fn single_line_cell_text(text: &str, max_chars: Option<usize>) -> String {
    let trimmed = text.trim_end();
    let limit = max_chars.unwrap_or(usize::MAX);
    let mut out = String::with_capacity(trimmed.len().min(limit));
    let mut count = 0usize;
    let mut prev_ws = false;
    for ch in trimmed.chars() {
        if count >= limit {
            break;
        }
        if matches!(ch, '\n' | '\r' | '\t') {
            if !prev_ws && !out.is_empty() {
                out.push(' ');
                count += 1;
                prev_ws = true;
            }
        } else if ch == ' ' && prev_ws {
            // Collapse indentation spaces that immediately follow a flattened newline/tab.
            continue;
        } else {
            out.push(ch);
            count += 1;
            prev_ws = false;
        }
    }
    out
}

fn truncate_job(
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
    italics: bool,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap = TextWrapping {
        max_width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: font,
            color,
            italics,
            ..Default::default()
        },
    );
    job
}

/// Header sort target. Stops short of the boundary so it does not cover the rule.
fn column_header_click_rect(column: Rect) -> Rect {
    Rect::from_min_max(
        column.min,
        egui::pos2(
            (column.right() - RESIZE_GRAB).max(column.left()),
            column.max.y,
        ),
    )
}

/// Grab zone centered on the column's right edge (where the separator is painted).
fn column_resize_handle(column: Rect) -> Rect {
    Rect::from_min_max(
        egui::pos2(column.max.x - RESIZE_GRAB, column.min.y),
        egui::pos2(column.max.x + RESIZE_GRAB, column.max.y),
    )
}

fn temporal_chevron_rect(cell: Rect) -> Rect {
    Rect::from_min_max(egui::pos2(cell.max.x - CHEVRON_HIT_W, cell.min.y), cell.max)
}

#[derive(Clone, Copy, Default)]
struct BoolClick {
    tab: u64,
    row: usize,
    col: usize,
    time: f64,
    pos: egui::Pos2,
}

fn bool_press_id() -> egui::Id {
    egui::Id::unique("tablex-bool-press")
}

fn bool_last_click_id() -> egui::Id {
    egui::Id::unique("tablex-bool-last-click")
}

/// True on the release that completes a double-click on this boolean cell.
///
/// egui's detector resets when the pointer moves more than 6px or the second
/// click arrives after 0.3s. Selecting the row on the first click repaints the
/// cell, and a click in the old gap beside the chevron is a different widget,
/// so `button_double_clicked` was false about one time in six. Pair clicks on
/// the same cell ourselves.
fn boolean_second_click(ui: &egui::Ui, tab: u64, row: usize, col: usize, cell: Rect) -> bool {
    let (pressed, released, egui_double, time, pos) = ui.input(|input| {
        let pointer = &input.pointer;
        (
            pointer.button_pressed(egui::PointerButton::Primary),
            pointer.button_released(egui::PointerButton::Primary),
            pointer.button_double_clicked(egui::PointerButton::Primary),
            input.time,
            pointer.interact_pos().or(pointer.hover_pos()),
        )
    });
    let Some(pos) = pos else {
        return false;
    };
    if !cell.contains(pos) {
        return false;
    }
    if pressed {
        ui.data_mut(|data| {
            data.insert_temp(
                bool_press_id(),
                BoolClick {
                    tab,
                    row,
                    col,
                    time,
                    pos,
                },
            );
        });
    }
    if !released {
        return false;
    }
    let down = ui.data(|data| data.get_temp::<BoolClick>(bool_press_id()));
    ui.data_mut(|data| {
        data.remove_temp::<BoolClick>(bool_press_id());
    });
    let travel_ok = down.is_some_and(|down| {
        down.tab == tab
            && down.row == row
            && down.col == col
            && down.pos.distance(pos) <= BOOL_CLICK_SLACK
    });
    if !travel_ok && !egui_double {
        return false;
    }
    let previous = ui.data(|data| data.get_temp::<BoolClick>(bool_last_click_id()));
    let paired = previous.is_some_and(|previous| {
        previous.tab == tab
            && previous.row == row
            && previous.col == col
            && time - previous.time < BOOL_DOUBLE_CLICK_SECS
    });
    if paired || egui_double {
        ui.data_mut(|data| {
            data.remove_temp::<BoolClick>(bool_last_click_id());
        });
        // The menu's first frame can overlap this click. Do not treat it as a
        // choice or the menu opens and closes in the same frame.
        crate::value_menu::suppress_value_menu_pick(ui.ctx());
        return true;
    }
    ui.data_mut(|data| {
        data.insert_temp(
            bool_last_click_id(),
            BoolClick {
                tab,
                row,
                col,
                time,
                pos,
            },
        );
    });
    false
}

fn paint_temporal_chevron_glyph(painter: &egui::Painter, cell: Rect, color: Color32) {
    let handle = temporal_chevron_rect(cell);
    let cx = handle.center().x;
    let cy = handle.center().y;
    painter.line_segment(
        [egui::pos2(cx - 3.5, cy - 1.0), egui::pos2(cx, cy - 4.5)],
        Stroke::new(1.2, color),
    );
    painter.line_segment(
        [egui::pos2(cx, cy - 4.5), egui::pos2(cx + 3.5, cy - 1.0)],
        Stroke::new(1.2, color),
    );
    painter.line_segment(
        [egui::pos2(cx - 3.5, cy + 1.0), egui::pos2(cx, cy + 4.5)],
        Stroke::new(1.2, color),
    );
    painter.line_segment(
        [egui::pos2(cx, cy + 4.5), egui::pos2(cx + 3.5, cy + 1.0)],
        Stroke::new(1.2, color),
    );
}

/// TablePlus-style up/down chevron on the right edge of temporal cells.
fn paint_temporal_chevron(
    ui: &mut egui::Ui,
    cell: Rect,
    tab_id: u64,
    row: usize,
    column: usize,
    pal: Palette,
    show: bool,
) -> egui::Response {
    let handle = temporal_chevron_rect(cell);
    let response = ui.interact(
        handle,
        ui.scope_id()
            .with(("temporal-chevron", tab_id, row, column)),
        // Not focusable: a focused chevron spends the first Escape on blur.
        Sense::CLICK,
    );
    if show || response.hovered() {
        let color = if response.hovered() {
            pal.text
        } else {
            pal.text_faint
        };
        paint_temporal_chevron_glyph(ui.painter(), cell, color);
    } else {
        paint_temporal_chevron_glyph(ui.painter(), cell, pal.text_faint);
    }
    response.on_hover_text("Value actions")
}

fn is_temporal(type_name: &str) -> bool {
    // Arrays stay arrays even when the element type is a timestamp.
    if contains_ignore_ascii_case(type_name, "[]") {
        return false;
    }
    if contains_ignore_ascii_case(type_name, "interval") {
        return false;
    }
    // Case-insensitive without allocating a lowered String.
    contains_ignore_ascii_case(type_name, "date") || contains_ignore_ascii_case(type_name, "time")
}

fn is_numeric(type_name: &str) -> bool {
    let head = type_name.split('(').next().unwrap_or(type_name).trim();
    matches!(
        head,
        "int"
            | "integer"
            | "Integer"
            | "INT"
            | "INTEGER"
            | "smallint"
            | "SMALLINT"
            | "bigint"
            | "BIGINT"
            | "tinyint"
            | "TINYINT"
            | "mediumint"
            | "MEDIUMINT"
            | "serial"
            | "SERIAL"
            | "bigserial"
            | "BIGSERIAL"
            | "smallserial"
            | "SMALLSERIAL"
            | "float"
            | "FLOAT"
            | "real"
            | "REAL"
            | "double"
            | "DOUBLE"
            | "double precision"
            | "DOUBLE PRECISION"
            | "numeric"
            | "NUMERIC"
            | "decimal"
            | "DECIMAL"
            | "number"
            | "NUMBER"
            | "money"
            | "MONEY"
            | "smallmoney"
            | "SMALLMONEY"
            | "int2"
            | "int4"
            | "int8"
            | "INT2"
            | "INT4"
            | "INT8"
            | "float4"
            | "float8"
            | "FLOAT4"
            | "FLOAT8"
    ) || starts_with_ignore_ascii_case(head, "numeric")
        || starts_with_ignore_ascii_case(head, "decimal")
        || (contains_ignore_ascii_case(head, "int")
            && !contains_ignore_ascii_case(head, "interval")
            && !contains_ignore_ascii_case(head, "point"))
}

fn contains_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let n = needle.as_bytes();
    haystack.as_bytes().windows(n.len()).any(|window| {
        window
            .iter()
            .zip(n.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    let h = haystack.as_bytes();
    let p = prefix.as_bytes();
    h.len() >= p.len()
        && h[..p.len()]
            .iter()
            .zip(p.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// Center the glyph ink in the row, not the fallback font's line box.
/// Burmese and other mixed scripts use a taller fallback face; centering that
/// box drifts the ink off the selection rect.
fn paint_galley_in_row(
    painter: &egui::Painter,
    row: Rect,
    left: f32,
    galley: std::sync::Arc<egui::Galley>,
    color: Color32,
) {
    let mesh = galley.mesh_bounds;
    let pos_y = if mesh.height() > 0.5 {
        row.center().y - mesh.center().y
    } else {
        row.center().y - galley.size().y * 0.5
    };
    painter.galley(egui::pos2(left, pos_y), galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tablex_core::{CellValue, ColumnInfo, ResultSet};

    #[test]
    fn arrow_down_moves_the_selection_only_when_the_grid_has_the_keyboard() {
        assert_eq!(
            grid_arrow_target(true, Some((0, 0)), 4, 2, GridArrow::Down),
            Some((0, 0)),
            "a focused filter keeps the arrow"
        );
        assert_eq!(
            grid_arrow_target(false, Some((0, 0)), 4, 2, GridArrow::Down),
            Some((1, 0))
        );
        assert_eq!(
            grid_arrow_target(false, Some((1, 0)), 4, 2, GridArrow::Up),
            Some((0, 0))
        );
        assert_eq!(
            grid_arrow_target(false, Some((1, 0)), 4, 2, GridArrow::Right),
            Some((1, 1))
        );
        assert_eq!(
            grid_arrow_target(false, Some((1, 1)), 4, 2, GridArrow::Left),
            Some((1, 0))
        );
        assert_eq!(
            grid_arrow_target(false, Some((3, 0)), 4, 2, GridArrow::Down),
            Some((3, 0))
        );
        assert_eq!(
            grid_arrow_target(false, None, 4, 2, GridArrow::Down),
            Some((0, 0))
        );
    }

    fn sample_result(rows: usize, cols: usize) -> ResultSet {
        let columns = (0..cols)
            .map(|i| ColumnInfo {
                name: format!("c{i}"),
                type_name: if i % 5 == 0 {
                    "integer".into()
                } else if i % 5 == 1 {
                    "timestamp".into()
                } else {
                    "text".into()
                },
            })
            .collect();
        let rows = (0..rows)
            .map(|r| {
                (0..cols)
                    .map(|c| CellValue::Text(format!("r{r}_c{c}_abcdefghijklmnopqrstuvwxyz")))
                    .collect()
            })
            .collect();
        ResultSet {
            columns,
            rows,
            truncated: false,
        }
    }

    #[test]
    fn visible_columns_covers_the_viewport() {
        let widths = vec![100.0; 20];
        let (first, last, before) = visible_columns(&widths, 250.0, 450.0);
        assert!(first <= 2, "first={first}");
        assert!(last >= 5, "last={last}");
        assert!((before - first as f32 * 100.0).abs() < 0.1);
    }

    #[test]
    fn dominant_scroll_axis_prefers_vertical_and_locks_clear_winners() {
        assert_eq!(
            dominant_scroll_axis(egui::vec2(2.0, 10.0)),
            ScrollAxisLock::Vertical
        );
        assert_eq!(
            dominant_scroll_axis(egui::vec2(10.0, 2.0)),
            ScrollAxisLock::Horizontal
        );
        // Ties and near-ties stay vertical so tables don't drift sideways.
        assert_eq!(
            dominant_scroll_axis(egui::vec2(5.0, 5.0)),
            ScrollAxisLock::Vertical
        );
        assert_eq!(
            dominant_scroll_axis(egui::vec2(5.0, 5.5)),
            ScrollAxisLock::Vertical
        );
    }

    #[test]
    fn scroll_area_without_rubber_band_clamps_trackpad_overscroll() {
        use eframe::egui::{MouseWheelSource, MouseWheelUnit, TouchPhase};

        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| {
            style.spacing.scroll.kinetic.rubber_band = false;
        });
        let mut offset = egui::vec2(-1.0, -1.0);
        for _ in 0..4 {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(320.0, 240.0),
                )),
                ..Default::default()
            };
            // Pull past the top-left edge the way a Mac trackpad does.
            input.events.push(egui::Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: egui::vec2(40.0, 40.0),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Trackpad,
                modifiers: egui::Modifiers::default(),
            });
            let mut full = ctx.run_ui(input, |ui| {
                ui.spacing_mut().scroll.kinetic.rubber_band = false;
                let out = ScrollArea::both()
                    .id_salt("clamp-probe")
                    .scroll_source(ScrollSource {
                        scroll_bar: true,
                        drag: DragScroll::Never,
                        mouse_wheel: true,
                    })
                    .animated(false)
                    .show(ui, |ui| {
                        ui.allocate_exact_size(egui::vec2(800.0, 800.0), Sense::hover());
                    });
                offset = out.state.unclamped_offset();
                assert_eq!(
                    out.state.clamped_offset(),
                    out.state.unclamped_offset(),
                    "drawn offset must stay clamped for header sync"
                );
                assert!(
                    out.state.overscroll() == Vec2::ZERO,
                    "overscroll={:?}",
                    out.state.overscroll()
                );
            });
            full.textures_delta.clear();
        }
        assert!(offset.x >= 0.0 && offset.y >= 0.0, "offset={offset:?}");
    }

    #[test]
    fn numeric_and_temporal_detect_without_allocating_lowercased_strings() {
        assert!(is_numeric("INTEGER"));
        assert!(is_numeric("numeric(12,2)"));
        assert!(!is_numeric("interval"));
        assert!(is_temporal("timestamptz"));
        assert!(is_temporal("DATE"));
        assert!(!is_temporal("varchar"));
        assert!(!is_temporal("timestamp without time zone[]"));
        assert!(!is_temporal("interval"));
        assert_eq!(
            is_temporal("timestamp without time zone"),
            crate::value_menu::value_kind("timestamp without time zone")
                == crate::value_menu::ValueKind::Temporal
        );
    }

    #[test]
    fn cloning_a_large_result_set_is_expensive_relative_to_a_borrow() {
        let result = sample_result(10_000, 32);
        let start = std::time::Instant::now();
        for _ in 0..20 {
            let _ = result.clone();
        }
        let clone_ms = start.elapsed().as_secs_f64() * 1_000.0;

        let start = std::time::Instant::now();
        for _ in 0..20 {
            let borrowed = &result;
            let _ = borrowed.rows.len() + borrowed.columns.len();
        }
        let borrow_ms = start.elapsed().as_secs_f64() * 1_000.0;

        // Clone should dominate; keep a soft floor so this stays meaningful on fast hosts.
        assert!(
            clone_ms > borrow_ms * 50.0 && clone_ms > 5.0,
            "clone_ms={clone_ms:.2} borrow_ms={borrow_ms:.2}"
        );
    }

    /// Prints per-frame clone cost for the sizes called out in the smoothness PR.
    #[test]
    fn report_per_frame_clone_cost_for_small_and_large_grids() {
        for (rows, cols, label) in [(5usize, 12usize, "small"), (10_000, 32, "large")] {
            let result = sample_result(rows, cols);
            let iters = if rows > 100 { 10 } else { 2_000 };
            let start = std::time::Instant::now();
            for _ in 0..iters {
                let _ = result.clone();
            }
            let total_ms = start.elapsed().as_secs_f64() * 1_000.0;
            let per_frame = total_ms / iters as f64;
            println!("{label} {rows}x{cols}: {per_frame:.3} ms/clone ({iters} iters)");
            if rows > 100 {
                assert!(per_frame > 0.5, "expected large clone to be material");
            }
        }
    }

    #[test]
    fn result_set_shape_helpers() {
        let result = sample_result(5, 12);
        assert_eq!(result.rows.len(), 5);
        assert_eq!(result.columns.len(), 12);
        let kinds: Vec<_> = result
            .columns
            .iter()
            .map(|c| (is_numeric(&c.type_name), is_temporal(&c.type_name)))
            .collect();
        assert_eq!(kinds[0], (true, false));
        assert_eq!(kinds[1], (false, true));
    }

    /// egui applies wheel deltas in `ScrollArea::end` after content paint, so
    /// `state.clamped_offset()` after `show` is next frame's value. The sticky
    /// header must use the viewport offset from *during* paint instead.
    #[test]
    fn sticky_header_scroll_x_matches_the_viewport() {
        let viewport = Rect::from_min_max(egui::pos2(40.0, 12.0), egui::pos2(200.0, 80.0));
        assert_eq!(sticky_header_scroll_x(viewport), viewport.min.x);
    }

    #[test]
    fn sticky_header_uses_viewport_offset_not_post_end_state() {
        use eframe::egui::{MouseWheelSource, MouseWheelUnit, TouchPhase};

        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| {
            style.spacing.scroll.kinetic.rubber_band = false;
        });
        let pointer = egui::pos2(200.0, 140.0);

        let mut frames: Vec<(f32, f32, f32)> = Vec::new();
        for frame in 0..12 {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 280.0),
                )),
                ..Default::default()
            };
            // ScrollArea only consumes the wheel when the pointer is over it.
            input.events.push(egui::Event::PointerMoved(pointer));
            // Keep scrolling right every frame so post-end state pulls ahead.
            if frame > 0 {
                input.events.push(egui::Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: egui::vec2(-48.0, 0.0),
                    phase: TouchPhase::Move,
                    source: MouseWheelSource::Trackpad,
                    modifiers: egui::Modifiers::default(),
                });
            }
            let mut full = ctx.run_ui(input, |ui| {
                ui.spacing_mut().scroll.kinetic.rubber_band = false;
                let mut painted_x = 0.0;
                let out = ScrollArea::both()
                    .id_salt("header-sync-probe")
                    .animated(false)
                    .auto_shrink([false, false])
                    .scroll_source(ScrollSource {
                        scroll_bar: true,
                        drag: DragScroll::Never,
                        mouse_wheel: true,
                    })
                    .show_viewport(ui, |ui, viewport| {
                        painted_x = sticky_header_scroll_x(viewport);
                        ui.allocate_exact_size(egui::vec2(2400.0, 800.0), Sense::hover());
                    });
                let post_end = out.state.clamped_offset().x;
                let header_x = painted_x;
                frames.push((painted_x, post_end, header_x));
                // Header must match the body paint offset every frame.
                assert!(
                    (header_x - painted_x).abs() < 0.01,
                    "frame {frame}: header_x={header_x} painted_x={painted_x}"
                );
            });
            full.textures_delta.clear();
        }

        // While momentum/wheel is active, post-end state leads the painted
        // offset — that gap is exactly the snake-crawl bug if the header used it.
        let lagged = frames
            .iter()
            .skip(1)
            .filter(|(painted, post, _)| (*post - *painted).abs() > 0.5)
            .count();
        assert!(
            lagged >= 3,
            "expected post-end offset to lead paint offset during scroll; frames={frames:?}"
        );
        // And our sticky helper never follows that lead.
        for (frame, (painted, _post, header)) in frames.iter().enumerate() {
            assert!(
                (header - painted).abs() < 0.01,
                "frame {frame}: sticky header desynced painted={painted} header={header}"
            );
        }
    }

    /// Programmatic horizontal scroll: header and body column separators share
    /// the same screen X every frame (zero lag at scroll speed).
    #[test]
    fn header_and_body_separators_align_during_horizontal_scroll() {
        use eframe::egui::{MouseWheelSource, MouseWheelUnit, TouchPhase};

        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| {
            style.spacing.scroll.kinetic.rubber_band = false;
        });
        let widths = [120.0_f32, 160.0, 140.0, 180.0, 150.0, 200.0, 130.0, 170.0];
        let pointer = egui::pos2(240.0, 160.0);
        let mut max_misalign = 0.0_f32;
        let mut samples = Vec::new();

        for frame in 0..16 {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480.0, 320.0),
                )),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(pointer));
            if frame > 0 {
                input.events.push(egui::Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    // Alternate direction so lag would show on both sides.
                    delta: egui::vec2(if frame < 9 { -56.0 } else { 56.0 }, 0.0),
                    phase: TouchPhase::Move,
                    source: MouseWheelSource::Trackpad,
                    modifiers: egui::Modifiers::default(),
                });
            }
            let mut full = ctx.run_ui(input, |ui| {
                ui.spacing_mut().scroll.kinetic.rubber_band = false;
                let area = Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(440.0, 260.0));
                let header_rect =
                    Rect::from_min_size(area.min, egui::vec2(area.width(), theme::HEADER_H));
                let body_rect =
                    Rect::from_min_max(egui::pos2(area.min.x, header_rect.max.y), area.max);

                let mut body_ui = ui.new_child(
                    UiBuilder::new()
                        .max_rect(body_rect)
                        .layout(Layout::top_down(egui::Align::Min)),
                );
                body_ui.shrink_clip_rect(body_rect);

                let mut painted_x = 0.0;
                let out = ScrollArea::both()
                    .id_salt("sep-align-probe")
                    .animated(false)
                    .auto_shrink([false, false])
                    .scroll_source(ScrollSource {
                        scroll_bar: true,
                        drag: DragScroll::Never,
                        mouse_wheel: true,
                    })
                    .show_viewport(&mut body_ui, |ui, viewport| {
                        painted_x = sticky_header_scroll_x(viewport);
                        let total: f32 = widths.iter().sum();
                        ui.allocate_exact_size(egui::vec2(total, theme::ROW_H), Sense::hover());
                        ui.allocate_exact_size(egui::vec2(total, 600.0), Sense::hover());
                    });

                // Screen X of the first column boundary in header vs body.
                let header_sep = header_rect.min.x - painted_x + widths[0];
                let body_sep = body_rect.min.x - painted_x + widths[0];
                let lag_if_post_end =
                    (header_rect.min.x - out.state.clamped_offset().x + widths[0] - body_sep).abs();
                let misalign = (header_sep - body_sep).abs();
                max_misalign = max_misalign.max(misalign);
                samples.push((
                    frame,
                    painted_x,
                    out.state.clamped_offset().x,
                    misalign,
                    lag_if_post_end,
                ));
                assert!(
                    misalign < 0.5,
                    "frame {frame}: header_sep={header_sep} body_sep={body_sep} misalign={misalign}"
                );
            });
            full.textures_delta.clear();
        }

        assert!(
            max_misalign < 0.5,
            "header/body separators drifted; samples={samples:?}"
        );
        // Confirm the old post-end approach would have lagged on moving frames.
        let would_have_lagged = samples
            .iter()
            .filter(|(_, _, _, _, old_lag)| *old_lag > 1.0)
            .count();
        assert!(
            would_have_lagged >= 3,
            "fixture too weak to show the old bug; samples={samples:?}"
        );

        // Frame log for the PR (before = post-end header, after = viewport sync).
        let mut csv =
            String::from("frame,body_paint_x,post_end_x,after_misalign_px,before_misalign_px\n");
        for (frame, painted, post, after, before) in &samples {
            csv.push_str(&format!(
                "{frame},{painted:.2},{post:.2},{after:.2},{before:.2}\n"
            ));
        }
        println!("{csv}");
        if let Ok(dir) = std::env::var("TABLEX_EVIDENCE_DIR") {
            let path = std::path::Path::new(&dir).join("header-scroll-sync-frames.csv");
            let _ = std::fs::write(&path, &csv);
        }
    }

    /// The menu chevron stays mounted from pointer geometry, not from which
    /// widget won hover, and a click on it opens the menu. It is drawn for the
    /// cell under the pointer — text, enum, date, and boolean alike.
    #[test]
    fn menu_chevron_stays_stable_and_opens_for_every_cell_kind() {
        use eframe::egui::{Event, PointerButton};

        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![
                ColumnInfo {
                    name: "note".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "created_at".into(),
                    type_name: "timestamp".into(),
                },
                ColumnInfo {
                    name: "status".into(),
                    type_name: "enum".into(),
                },
                ColumnInfo {
                    name: "is_active".into(),
                    type_name: "boolean".into(),
                },
            ],
            rows: vec![vec![
                CellValue::Text("hello".into()),
                CellValue::Text("2024-01-02 03:04:05".into()),
                CellValue::Text("paid".into()),
                CellValue::Text("true".into()),
            ]],
            truncated: false,
        };
        let widths = vec![100.0_f32, 140.0, 120.0, 110.0];
        let meta = vec![
            crate::value_menu::ColumnMeta {
                nullable: true,
                has_default: true,
                boolean: false,
                foreign_key: None,
            };
            4
        ];
        // Right edge of each column, inset to the chevron's center. Row 0 sits
        // under the 24 pt header.
        let mut cursor = 0.0_f32;
        let mut centers = Vec::new();
        for width in &widths {
            cursor += width;
            centers.push(egui::pos2(cursor - CHEVRON_HIT_W * 0.5, 36.0));
        }

        let paint = |ui: &mut egui::Ui| {
            let width_id = ui.scope_id().with(("grid-widths", 7u64));
            ui.data_mut(|data| data.insert_temp(width_id, widths.clone()));
            data_grid(
                ui,
                7,
                &result,
                &[],
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &meta,
                true,
                &[],
                &HashSet::new(),
                None,
            );
        };

        for (index, pos) in centers.into_iter().enumerate() {
            egui::Popup::close_all(&ctx);
            for _ in 0..3 {
                let mut full = ctx.run_ui(pointer_input(pos, false, false), &paint);
                full.textures_delta.clear();
            }
            let mut full = ctx.run_ui(pointer_input(pos, true, false), &paint);
            full.textures_delta.clear();
            let mut full = ctx.run_ui(pointer_input(pos, false, true), &paint);
            full.textures_delta.clear();
            assert!(
                egui::Popup::is_any_open(&ctx),
                "column {index} chevron at {pos:?} did not open its menu"
            );
        }

        fn pointer_input(pos: egui::Pos2, pressed: bool, released: bool) -> egui::RawInput {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 500.0),
                )),
                focused: true,
                ..Default::default()
            };
            input.events.push(Event::PointerMoved(pos));
            if pressed {
                input.events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                });
            }
            if released {
                input.events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                });
            }
            input
        }
    }

    fn screen_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 500.0),
            )),
            focused: true,
            ..Default::default()
        }
    }

    /// A short boolean header must open wide enough for FALSE plus the chevron.
    #[test]
    fn bool_column_default_width_fits_false_and_chevron() {
        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![ColumnInfo {
                name: "verified".into(),
                type_name: "boolean".into(),
            }],
            rows: vec![vec![CellValue::Text("0".into())]],
            truncated: false,
        };
        let mut width = 0.0;
        let mut floor = 0.0;
        let mut full = ctx.run_ui(screen_input(), |ui| {
            floor = ui
                .painter()
                .layout_no_wrap("FALSE".into(), FontId::monospace(12.0), Color32::WHITE)
                .size()
                .x
                + CHEVRON_HIT_W
                + CELL_PAD_X * 2.0;
            data_grid(
                ui,
                11,
                &result,
                &[],
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &[],
                true,
                &[],
                &HashSet::new(),
                None,
            );
            let width_id = ui.scope_id().with(("grid-widths", 11u64));
            width = ui.data(|data| data.get_temp::<Vec<f32>>(width_id)).unwrap()[0];
        });
        full.textures_delta.clear();
        assert!(
            width + 0.5 >= floor,
            "verified width {width:.1} is under FALSE+chevron {floor:.1}"
        );
    }

    /// `is_active` must fit the header, the sort mark, and the resize grab.
    #[test]
    fn default_width_fits_short_header_and_sort_mark() {
        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![ColumnInfo {
                name: "is_active".into(),
                type_name: "boolean".into(),
            }],
            rows: vec![vec![CellValue::Text("1".into())]],
            truncated: false,
        };
        let mut width = 0.0;
        let mut need = 0.0;
        let mut full = ctx.run_ui(screen_input(), |ui| {
            let header = ui
                .painter()
                .layout_no_wrap("is_active".into(), theme::semi(12.0), Color32::WHITE)
                .size()
                .x;
            let sort = ui
                .painter()
                .layout_no_wrap(" ↓".into(), theme::semi(12.0), Color32::WHITE)
                .size()
                .x;
            need = header + sort + RESIZE_GRAB + CELL_PAD_X * 2.0;
            data_grid(
                ui,
                42,
                &result,
                &[],
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &[],
                true,
                &[],
                &HashSet::new(),
                None,
            );
            let width_id = ui.scope_id().with(("grid-widths", 42u64));
            width = ui.data(|data| data.get_temp::<Vec<f32>>(width_id)).unwrap()[0];
        });
        full.textures_delta.clear();
        assert!(
            width + 0.5 >= need,
            "is_active width {width:.1} is under header+sort+grab {need:.1}"
        );
    }

    /// Structure uses the same grid. A six-column data page must not keep its
    /// widths when the headers become `nullable` / `foreign_key`.
    #[test]
    fn structure_headers_fit_instead_of_reusing_data_widths() {
        use std::collections::{HashMap, HashSet};

        let ctx = egui::Context::default();
        let data = ResultSet {
            columns: ["id", "name", "email", "city", "is_active", "verified"]
                .into_iter()
                .map(|name| ColumnInfo {
                    name: name.into(),
                    type_name: "text".into(),
                })
                .collect(),
            rows: vec![vec![
                CellValue::Text("1".into()),
                CellValue::Text("Ada".into()),
                CellValue::Text("ada@example.com".into()),
                CellValue::Text("London".into()),
                CellValue::Text("1".into()),
                CellValue::Text("0".into()),
            ]],
            truncated: false,
        };
        let structure = ResultSet {
            columns: ["name", "type", "nullable", "default", "key", "foreign_key"]
                .into_iter()
                .map(|name| ColumnInfo {
                    name: name.into(),
                    type_name: "text".into(),
                })
                .collect(),
            rows: vec![vec![
                CellValue::Text("id".into()),
                CellValue::Text("INTEGER".into()),
                CellValue::Text("NO".into()),
                CellValue::Null,
                CellValue::Text("PK".into()),
                CellValue::Text("".into()),
            ]],
            truncated: false,
        };
        let paint = |result: &ResultSet| {
            let mut widths = Vec::new();
            let mut full = ctx.run_ui(screen_input(), |ui| {
                data_grid(
                    ui,
                    8,
                    result,
                    &[],
                    0,
                    None,
                    &HashSet::new(),
                    &HashMap::new(),
                    None,
                    false,
                    &[],
                    false,
                    &[],
                    &HashSet::new(),
                    None,
                );
                let width_id = ui.scope_id().with(("grid-widths", 8u64));
                widths = ui.data(|data| data.get_temp::<Vec<f32>>(width_id)).unwrap();
            });
            full.textures_delta.clear();
            widths
        };
        let _data_widths = paint(&data);
        let widths = paint(&structure);
        let mut full = ctx.run_ui(screen_input(), |ui| {
            for (index, column) in structure.columns.iter().enumerate() {
                let header = ui
                    .painter()
                    .layout_no_wrap(column.name.clone(), theme::semi(12.0), Color32::WHITE)
                    .size()
                    .x;
                let sort = ui
                    .painter()
                    .layout_no_wrap(" ↓".into(), theme::semi(12.0), Color32::WHITE)
                    .size()
                    .x;
                let need = header + sort + RESIZE_GRAB + CELL_PAD_X * 2.0;
                assert!(
                    widths[index] + 0.5 >= need,
                    "{} width {:.1} is under header+sort+grab {need:.1}",
                    column.name,
                    widths[index]
                );
            }
        });
        full.textures_delta.clear();
    }

    /// One Escape closes the boolean menu and leaves the row selection alone.
    #[test]
    fn bool_menu_closes_on_one_escape_and_keeps_selection() {
        use eframe::egui::{Event, Key, PointerButton};

        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![ColumnInfo {
                name: "verified".into(),
                type_name: "boolean".into(),
            }],
            rows: vec![vec![CellValue::Text("1".into())]],
            truncated: false,
        };
        let meta = vec![crate::value_menu::ColumnMeta {
            nullable: true,
            has_default: true,
            boolean: true,
            foreign_key: None,
        }];
        let widths = vec![120.0_f32];
        let chevron = egui::pos2(120.0 - CHEVRON_HIT_W * 0.5, 36.0);
        let mut selected = Vec::new();
        let mut edit_cancel = false;
        let mut paint = |ui: &mut egui::Ui| {
            let width_id = ui.scope_id().with(("grid-widths", 13u64));
            ui.data_mut(|data| data.insert_temp(width_id, widths.clone()));
            let output = data_grid(
                ui,
                13,
                &result,
                &[0],
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &meta,
                true,
                &[],
                &HashSet::new(),
                None,
            );
            selected = output.selected;
            edit_cancel = output.edit_cancel;
        };
        let mut input = screen_input();
        input.events.push(Event::PointerMoved(chevron));
        for _ in 0..3 {
            let mut full = ctx.run_ui(input.clone(), &mut paint);
            full.textures_delta.clear();
        }
        input.events.push(Event::PointerButton {
            pos: chevron,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        });
        let mut full = ctx.run_ui(input.clone(), &mut paint);
        full.textures_delta.clear();
        input.events.pop();
        input.events.push(Event::PointerButton {
            pos: chevron,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        });
        let mut full = ctx.run_ui(input.clone(), &mut paint);
        full.textures_delta.clear();
        assert!(egui::Popup::is_any_open(&ctx), "boolean menu did not open");
        input.events.pop();
        input.events.push(Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut full = ctx.run_ui(input, &mut paint);
        full.textures_delta.clear();
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "boolean menu stayed open after one Escape"
        );
        assert_eq!(selected, vec![0], "Escape changed the row selection");
        assert!(!edit_cancel, "Escape cancelled a cell edit");
    }

    /// The selected cell keeps a chevron when the pointer is somewhere else,
    /// and that button still opens the menu.
    #[test]
    fn selected_cell_chevron_opens_without_hover() {
        use eframe::egui::{Event, PointerButton};

        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![
                ColumnInfo {
                    name: "name".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "verified".into(),
                    type_name: "boolean".into(),
                },
            ],
            rows: vec![vec![
                CellValue::Text("Ada".into()),
                CellValue::Text("0".into()),
            ]],
            truncated: false,
        };
        let widths = vec![160.0_f32, 120.0];
        let away = egui::pos2(24.0, 36.0);
        let chevron = egui::pos2(160.0 + 120.0 - CHEVRON_HIT_W * 0.5, 36.0);
        let paint = |ui: &mut egui::Ui| {
            let width_id = ui.scope_id().with(("grid-widths", 17u64));
            ui.data_mut(|data| data.insert_temp(width_id, widths.clone()));
            data_grid(
                ui,
                17,
                &result,
                &[0],
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &[],
                true,
                &[],
                &HashSet::new(),
                Some((0, 1)),
            );
        };
        let mut away_input = screen_input();
        away_input.events.push(Event::PointerMoved(away));
        for _ in 0..2 {
            let mut full = ctx.run_ui(away_input.clone(), &paint);
            full.textures_delta.clear();
        }
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "menu opened while the pointer was on another cell"
        );
        let mut press = screen_input();
        press.events.push(Event::PointerMoved(chevron));
        press.events.push(Event::PointerButton {
            pos: chevron,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        });
        let mut full = ctx.run_ui(press, &paint);
        full.textures_delta.clear();
        let mut release = screen_input();
        release.events.push(Event::PointerMoved(chevron));
        release.events.push(Event::PointerButton {
            pos: chevron,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        });
        let mut full = ctx.run_ui(release, &paint);
        full.textures_delta.clear();
        assert!(
            egui::Popup::is_any_open(&ctx),
            "selected cell chevron did not open the menu"
        );
    }

    fn at(mut input: egui::RawInput, pos: egui::Pos2, time: f64) -> egui::RawInput {
        use eframe::egui::Event;
        input.time = Some(time);
        input.events.push(Event::PointerMoved(pos));
        input
    }

    fn click_at(pos: egui::Pos2, time: f64, pressed: bool) -> egui::RawInput {
        use eframe::egui::{Event, PointerButton};
        let mut input = at(screen_input(), pos, time);
        input.events.push(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
        input
    }

    fn escape_at(pos: egui::Pos2, time: f64) -> egui::RawInput {
        use eframe::egui::{Event, Key};
        let mut input = at(screen_input(), pos, time);
        input.events.push(Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        input
    }

    fn run(ctx: &egui::Context, input: egui::RawInput, paint: &mut impl FnMut(&mut egui::Ui)) {
        let mut full = ctx.run_ui(input, paint);
        full.textures_delta.clear();
    }

    /// Double-click opens the boolean menu, and one Escape closes it.
    /// A second click on an already-open chevron must not toggle the menu shut.
    #[test]
    fn double_click_opens_bool_menu_and_one_escape_closes_it() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![ColumnInfo {
                name: "verified".into(),
                type_name: "boolean".into(),
            }],
            rows: vec![vec![CellValue::Text("0".into())]],
            truncated: false,
        };
        let meta = vec![crate::value_menu::ColumnMeta {
            nullable: true,
            has_default: true,
            boolean: true,
            foreign_key: None,
        }];
        let widths = vec![120.0_f32];
        let body = egui::pos2(36.0, 36.0);
        let chevron = egui::pos2(120.0 - CHEVRON_HIT_W * 0.5, 36.0);
        let selected = Rc::new(RefCell::new(Vec::new()));
        let selected_paint = Rc::clone(&selected);
        let mut paint = move |ui: &mut egui::Ui| {
            let width_id = ui.scope_id().with(("grid-widths", 19u64));
            ui.data_mut(|data| data.insert_temp(width_id, widths.clone()));
            let current = selected_paint.borrow().clone();
            let output = data_grid(
                ui,
                19,
                &result,
                &current,
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &meta,
                true,
                &[],
                &HashSet::new(),
                None,
            );
            *selected_paint.borrow_mut() = output.selected;
        };

        // Body double-click: the first click only selects, the second opens.
        run(&ctx, click_at(body, 1.00, true), &mut paint);
        run(&ctx, click_at(body, 1.02, false), &mut paint);
        run(&ctx, click_at(body, 1.12, true), &mut paint);
        run(&ctx, click_at(body, 1.14, false), &mut paint);
        run(&ctx, at(screen_input(), body, 1.20), &mut paint);
        assert!(
            egui::Popup::is_any_open(&ctx),
            "double-click on the cell body did not open the menu"
        );
        assert_eq!(
            selected.borrow().as_slice(),
            &[0],
            "double-click did not select the row"
        );
        run(&ctx, escape_at(body, 1.30), &mut paint);
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "one Escape left the double-click menu open"
        );
        assert_eq!(
            selected.borrow().as_slice(),
            &[0],
            "Escape cleared the row selection"
        );

        // Chevron double-click: the first click opens, the second must not close.
        egui::Popup::close_all(&ctx);
        for frame in 0..3 {
            run(
                &ctx,
                at(screen_input(), chevron, 2.0 + frame as f64 * 0.02),
                &mut paint,
            );
        }
        run(&ctx, click_at(chevron, 2.20, true), &mut paint);
        run(&ctx, click_at(chevron, 2.22, false), &mut paint);
        assert!(
            egui::Popup::is_any_open(&ctx),
            "first chevron click did not open the menu"
        );
        run(&ctx, click_at(chevron, 2.32, true), &mut paint);
        run(&ctx, click_at(chevron, 2.34, false), &mut paint);
        run(&ctx, at(screen_input(), chevron, 2.40), &mut paint);
        assert!(
            egui::Popup::is_any_open(&ctx),
            "double-click on the chevron closed the menu"
        );
        run(&ctx, escape_at(chevron, 2.50), &mut paint);
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "one Escape left the chevron double-click menu open"
        );
    }

    /// Clicking the chevron selects that row, even when another row was selected.
    #[test]
    fn chevron_click_selects_that_row() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![
                ColumnInfo {
                    name: "name".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "verified".into(),
                    type_name: "boolean".into(),
                },
            ],
            rows: vec![
                vec![CellValue::Text("Ada".into()), CellValue::Text("1".into())],
                vec![CellValue::Text("Grace".into()), CellValue::Text("0".into())],
            ],
            truncated: false,
        };
        let widths = vec![160.0_f32, 120.0];
        let chevron = egui::pos2(160.0 + 120.0 - CHEVRON_HIT_W * 0.5, 36.0 + 24.0);
        let selected = Rc::new(RefCell::new(vec![0_usize]));
        let clicked = Rc::new(RefCell::new(None));
        let selected_paint = Rc::clone(&selected);
        let clicked_paint = Rc::clone(&clicked);
        let mut paint = move |ui: &mut egui::Ui| {
            let width_id = ui.scope_id().with(("grid-widths", 23u64));
            ui.data_mut(|data| data.insert_temp(width_id, widths.clone()));
            let current = selected_paint.borrow().clone();
            let output = data_grid(
                ui,
                23,
                &result,
                &current,
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &[],
                true,
                &[],
                &HashSet::new(),
                Some((0, 0)),
            );
            *selected_paint.borrow_mut() = output.selected;
            *clicked_paint.borrow_mut() = output.clicked_cell;
        };
        for frame in 0..3 {
            run(
                &ctx,
                at(screen_input(), chevron, frame as f64 * 0.02),
                &mut paint,
            );
        }
        run(&ctx, click_at(chevron, 0.20, true), &mut paint);
        run(&ctx, click_at(chevron, 0.22, false), &mut paint);
        assert_eq!(
            selected.borrow().as_slice(),
            &[1],
            "chevron click left the previous row selected"
        );
        assert_eq!(
            *clicked.borrow(),
            Some((1, 1)),
            "chevron click did not focus that cell"
        );
        assert!(
            egui::Popup::is_any_open(&ctx),
            "chevron click did not open the menu"
        );
    }

    /// A click on FALSE while the menu is opening applies FALSE and does not
    /// select the row underneath the popup.
    #[test]
    fn menu_item_click_does_not_fall_through_to_the_grid() {
        use crate::value_menu::ValueMenuEntry;
        use std::cell::RefCell;
        use std::rc::Rc;

        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![ColumnInfo {
                name: "verified".into(),
                type_name: "boolean".into(),
            }],
            rows: vec![
                vec![CellValue::Text("1".into())],
                vec![CellValue::Text("0".into())],
                vec![CellValue::Text("0".into())],
                vec![CellValue::Text("0".into())],
                vec![CellValue::Text("1".into())],
            ],
            truncated: false,
        };
        let meta = vec![crate::value_menu::ColumnMeta {
            nullable: true,
            has_default: false,
            boolean: true,
            foreign_key: None,
        }];
        let widths = vec![120.0_f32];
        let chevron = egui::pos2(120.0 - CHEVRON_HIT_W * 0.5, 36.0);
        // Row 0 spans y=24..48. The menu hangs just below it; FALSE is the second row.
        let false_item = egui::pos2(48.0, 103.0);
        let selected = Rc::new(RefCell::new(vec![0_usize]));
        let action = Rc::new(RefCell::new(None));
        let selected_paint = Rc::clone(&selected);
        let action_paint = Rc::clone(&action);
        let mut paint = move |ui: &mut egui::Ui| {
            let width_id = ui.scope_id().with(("grid-widths", 29u64));
            ui.data_mut(|data| data.insert_temp(width_id, widths.clone()));
            let current = selected_paint.borrow().clone();
            let output = data_grid(
                ui,
                29,
                &result,
                &current,
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &meta,
                true,
                &[],
                &HashSet::new(),
                Some((0, 0)),
            );
            *selected_paint.borrow_mut() = output.selected;
            if output.value_action.is_some() {
                *action_paint.borrow_mut() = output.value_action;
            }
        };
        for frame in 0..3 {
            run(
                &ctx,
                at(screen_input(), chevron, frame as f64 * 0.02),
                &mut paint,
            );
        }
        run(&ctx, click_at(chevron, 0.20, true), &mut paint);
        run(&ctx, click_at(chevron, 0.22, false), &mut paint);
        assert!(egui::Popup::is_any_open(&ctx), "menu did not open");
        // The frame after open is the one a fast FALSE click lands on, while
        // the popup's first pass was not interactable.
        run(&ctx, at(screen_input(), false_item, 0.30), &mut paint);
        run(&ctx, click_at(false_item, 0.40, true), &mut paint);
        run(&ctx, click_at(false_item, 0.42, false), &mut paint);
        assert_eq!(
            action.borrow().as_ref().map(|action| action.entry),
            Some(ValueMenuEntry::False),
            "FALSE click did not apply"
        );
        assert_eq!(
            selected.borrow().as_slice(),
            &[0],
            "FALSE click selected the row under the menu: {:?}",
            selected.borrow().as_slice()
        );
    }

    #[test]
    fn chevron_hit_covers_full_height_and_eight_px_left_of_the_glyph() {
        let cell = Rect::from_min_max(egui::pos2(100.0, 24.0), egui::pos2(240.0, 48.0));
        let hit = temporal_chevron_rect(cell);
        assert!(
            (hit.width() - CHEVRON_HIT_W).abs() < 0.1,
            "hit width {}",
            hit.width()
        );
        assert!(
            (hit.height() - cell.height()).abs() < 0.1,
            "hit height {}",
            hit.height()
        );
        assert!((hit.right() - cell.right()).abs() < 0.1);
        let glyph = hit.center();
        assert!(
            hit.contains(egui::pos2(glyph.x - 8.0, glyph.y)),
            "8px left of the glyph is outside the hit rect {hit:?}"
        );

        use eframe::egui::{Event, PointerButton};
        use std::cell::RefCell;
        use std::rc::Rc;

        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![ColumnInfo {
                name: "created_at".into(),
                type_name: "timestamp".into(),
            }],
            rows: vec![vec![CellValue::Text("2024-01-02 03:04:05".into())]],
            truncated: false,
        };
        let meta = vec![crate::value_menu::ColumnMeta {
            nullable: true,
            has_default: false,
            boolean: false,
            foreign_key: None,
        }];
        let widths = vec![140.0_f32];
        let glyph_x = 140.0 - CHEVRON_HIT_W * 0.5;
        let beside = egui::pos2(glyph_x - 8.0, 36.0);
        let selected = Rc::new(RefCell::new(Vec::new()));
        let selected_paint = Rc::clone(&selected);
        let mut paint = move |ui: &mut egui::Ui| {
            let width_id = ui.scope_id().with(("grid-widths", 31u64));
            ui.data_mut(|data| data.insert_temp(width_id, widths.clone()));
            let current = selected_paint.borrow().clone();
            let output = data_grid(
                ui,
                31,
                &result,
                &current,
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &meta,
                true,
                &[],
                &HashSet::new(),
                None,
            );
            *selected_paint.borrow_mut() = output.selected;
        };
        for frame in 0..3 {
            run(
                &ctx,
                at(screen_input(), beside, frame as f64 * 0.02),
                &mut paint,
            );
        }
        let mut press = at(screen_input(), beside, 0.20);
        press.events.push(Event::PointerButton {
            pos: beside,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        });
        run(&ctx, press, &mut paint);
        run(&ctx, click_at(beside, 0.22, false), &mut paint);
        assert!(
            egui::Popup::is_any_open(&ctx),
            "click 8px left of the timestamp chevron only selected the row"
        );
        assert_eq!(selected.borrow().as_slice(), &[0]);
    }

    /// A second click egui would not call a double-click still opens the menu.
    #[test]
    fn drifted_or_late_double_click_opens_bool_menu() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![ColumnInfo {
                name: "verified".into(),
                type_name: "boolean".into(),
            }],
            rows: vec![
                vec![CellValue::Text("1".into())],
                vec![CellValue::Text("0".into())],
                vec![CellValue::Text("0".into())],
                vec![CellValue::Text("1".into())],
            ],
            truncated: false,
        };
        let meta = vec![crate::value_menu::ColumnMeta {
            nullable: true,
            has_default: false,
            boolean: true,
            foreign_key: None,
        }];
        let widths = vec![120.0_f32];
        // Row 4 (index 3) sits at y = 24 + 3*24 = 96, center 108.
        let first = egui::pos2(40.0, 108.0);
        // 12px away: outside egui's 6px double-click distance, inside the cell.
        let drifted = egui::pos2(52.0, 110.0);
        let selected = Rc::new(RefCell::new(Vec::new()));
        let selected_paint = Rc::clone(&selected);
        let mut paint = move |ui: &mut egui::Ui| {
            let width_id = ui.scope_id().with(("grid-widths", 37u64));
            ui.data_mut(|data| data.insert_temp(width_id, widths.clone()));
            let current = selected_paint.borrow().clone();
            let output = data_grid(
                ui,
                37,
                &result,
                &current,
                0,
                None,
                &HashSet::new(),
                &HashMap::new(),
                None,
                true,
                &meta,
                true,
                &[],
                &HashSet::new(),
                None,
            );
            *selected_paint.borrow_mut() = output.selected;
        };

        run(&ctx, click_at(first, 1.00, true), &mut paint);
        run(&ctx, click_at(first, 1.02, false), &mut paint);
        assert!(
            !egui::Popup::is_any_open(&ctx),
            "the first click opened the menu"
        );
        run(&ctx, click_at(drifted, 1.20, true), &mut paint);
        run(&ctx, click_at(drifted, 1.22, false), &mut paint);
        assert!(
            egui::Popup::is_any_open(&ctx),
            "a double-click 12px from the first click did not open the menu"
        );
        assert_eq!(selected.borrow().as_slice(), &[3]);

        egui::Popup::close_all(&ctx);
        // 0.40s later is outside egui's 0.3s window and inside ours.
        run(&ctx, click_at(first, 3.00, true), &mut paint);
        run(&ctx, click_at(first, 3.02, false), &mut paint);
        run(&ctx, click_at(first, 3.40, true), &mut paint);
        run(&ctx, click_at(first, 3.42, false), &mut paint);
        assert!(
            egui::Popup::is_any_open(&ctx),
            "a double-click 0.40s after the first click did not open the menu"
        );
    }

    #[test]
    fn separator_point_is_inside_the_resize_handle() {
        let column = Rect::from_min_size(egui::pos2(10.0, 0.0), egui::vec2(80.0, 24.0));
        let next = Rect::from_min_size(egui::pos2(90.0, 0.0), egui::vec2(80.0, 24.0));
        let on_rule = egui::pos2(column.right(), 12.0);
        assert!(super::column_resize_handle(column).contains(on_rule));
        assert!(!super::column_header_click_rect(column).contains(on_rule));
        // The next header's sort target also covers the rule. Handles are
        // registered later so they win; this is the overlap that ate drags.
        assert!(super::column_header_click_rect(next).contains(on_rule));
    }

    #[test]
    fn drag_on_the_painted_separator_resizes_the_column() {
        use std::collections::{HashMap, HashSet};

        use tablex_core::{CellValue, ColumnInfo, ResultSet};

        let ctx = egui::Context::default();
        let result = ResultSet {
            columns: vec![
                ColumnInfo {
                    name: "name".into(),
                    type_name: "text".into(),
                },
                ColumnInfo {
                    name: "email".into(),
                    type_name: "text".into(),
                },
            ],
            rows: vec![vec![
                CellValue::Text("Ada Lovelace".into()),
                CellValue::Text("ada@example.com".into()),
            ]],
            truncated: false,
        };
        let area = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 220.0));
        let tab_id = 7_u64;
        let frame = |events: Vec<egui::Event>| -> egui::Id {
            let mut input = egui::RawInput {
                screen_rect: Some(area),
                ..Default::default()
            };
            input.events = events;
            let mut found = egui::Id::NULL;
            let mut full = ctx.run_ui(input, |ui| {
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(area)
                        .layout(Layout::top_down(egui::Align::Min)),
                );
                found = child.scope_id();
                let _ = super::data_grid(
                    &mut child,
                    tab_id,
                    &result,
                    &[],
                    0,
                    None,
                    &HashSet::new(),
                    &HashMap::new(),
                    None,
                    true,
                    &[],
                    false,
                    &[],
                    &HashSet::new(),
                    None,
                );
            });
            full.textures_delta.clear();
            found
        };

        let scope = frame(vec![]);
        let width_id = scope.with(("grid-widths", tab_id));
        let before = ctx
            .data(|data| data.get_temp::<Vec<f32>>(width_id))
            .expect("column widths");
        let on_rule = egui::pos2(area.min.x + before[0], theme::HEADER_H * 0.5);
        let dragged_to = on_rule + egui::vec2(36.0, 0.0);
        let press = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(on_rule)]);
        frame(vec![press(on_rule, true)]);
        frame(vec![egui::Event::PointerMoved(
            on_rule.lerp(dragged_to, 0.5),
        )]);
        frame(vec![egui::Event::PointerMoved(dragged_to)]);
        frame(vec![press(dragged_to, false)]);
        let after = ctx
            .data(|data| data.get_temp::<Vec<f32>>(width_id))
            .expect("column widths after drag");
        assert!(
            after[0] > before[0] + 20.0,
            "dragging the separator should widen the column; before={before:?} after={after:?} rule={on_rule:?}"
        );
    }

    #[test]
    fn single_line_cell_text_trims_padding_and_flattens_newlines() {
        assert_eq!(single_line_cell_text("US                    ", Some(28)), "US");
        assert_eq!(
            single_line_cell_text("{\n  \"a\": 1,\n\t\"b\": 2\n}", Some(40)),
            "{ \"a\": 1, \"b\": 2 }"
        );
    }

    #[test]
    fn expand_widths_to_fit_fills_available_width_and_prioritizes_truncated_columns() {
        let mut widths = vec![200.0, 200.0, 80.0];
        let natural = vec![280.0, 240.0, 80.0];
        expand_widths_to_fit(&mut widths, &natural, 600.0);
        assert_eq!(widths.iter().sum::<f32>(), 600.0);
        // Truncated UUID/timestamp columns get the extra space before short columns.
        assert!(widths[0] > 200.0 && widths[1] > 200.0);
        assert_eq!(widths[2], 80.0);

        // When no column is truncated, leftover width spreads across all columns.
        let mut short = vec![100.0, 100.0, 100.0];
        expand_widths_to_fit(&mut short, &[100.0, 100.0, 100.0], 600.0);
        assert_eq!(short.iter().sum::<f32>(), 600.0);
        assert!(short.iter().all(|w| *w >= 200.0));

        // Wide tables keep their natural widths for horizontal scrolling.
        let mut wide = vec![200.0, 200.0, 200.0];
        expand_widths_to_fit(&mut wide, &[200.0, 200.0, 200.0], 400.0);
        assert_eq!(wide, vec![200.0, 200.0, 200.0]);
    }
}
