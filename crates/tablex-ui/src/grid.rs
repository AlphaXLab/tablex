//! Compact result grid: sticky header, resizable columns, zebra rows, and
//! row selection for the inspector.
//!
//! Layout follows TablePlus: capped auto column widths with ellipsis, numeric
//! right-align, dim right-aligned NULL, and a chevron affordance on temporal
//! cells.

use std::collections::{HashMap, HashSet};

use eframe::egui::scroll_area::{DragScroll, ScrollBarVisibility, ScrollSource};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Rangef, Rect, ScrollArea,
    Sense, Stroke, StrokeKind, UiBuilder, Vec2,
};
use tablex_core::{CellValue, ColumnInfo, ResultSet};

use crate::theme::{self, Palette};

/// Minimum column width when dragging or auto-sizing.
const COL_MIN: f32 = 64.0;
/// Cap for first-open auto widths so long UUIDs / URLs / Unicode truncate.
const COL_AUTO_MAX: f32 = 200.0;
/// Cap while the user is dragging a resize handle.
const COL_DRAG_MAX: f32 = 640.0;
/// Cap for double-click "fit to content".
const COL_FIT_MAX: f32 = 420.0;
const CELL_PAD_X: f32 = 8.0;
const TEMPORAL_CHEVRON: f32 = 14.0;
/// Idle time after the last non-zero scroll delta before releasing axis lock.
const SCROLL_GESTURE_IDLE: f32 = 0.12;
/// How much larger the dominant axis must be to lock a fresh gesture.
const SCROLL_AXIS_LOCK_RATIO: f32 = 1.15;

pub struct GridEdit {
    pub tab_id: u64,
    pub row: usize,
    pub column: usize,
    pub text: String,
    /// Grab the caret on the frame the edit opens.
    pub focus: bool,
}

/// Action chosen from the temporal cell ⌃⌄ menu.
#[derive(Debug, Clone)]
pub enum TemporalPick {
    Null { row: usize, column: usize },
    Default { row: usize, column: usize },
    Now { row: usize, column: usize },
    Manual { row: usize, column: usize, text: String },
    DatePicker {
        row: usize,
        column: usize,
        anchor: egui::Rect,
        text: String,
        type_name: String,
    },
}

pub struct GridOutput {
    pub selected: Vec<usize>,
    pub anchor: usize,
    pub header_clicked: Option<String>,
    /// Double-click started an edit on this cell.
    pub started_edit: Option<(usize, usize, String)>,
    pub edit_commit: bool,
    pub edit_cancel: bool,
    pub temporal_pick: Option<TemporalPick>,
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
    column_nullable: &[bool],
) -> GridOutput {
    let pal = theme::palette(ui.visuals().dark_mode);
    if result.columns.is_empty() && result.rows.is_empty() {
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
            temporal_pick: None,
        };
    }

    // Stay inside the caller's clip. A larger `max_rect` would let the header
    // and scrolled cell text paint over the toolbar.
    let area = ui.max_rect().intersect(ui.clip_rect());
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
            temporal_pick: None,
        };
    }

    ui.painter()
        .rect_filled(body_rect, CornerRadius::ZERO, pal.canvas);

    // Session-scoped widths per result tab — survive navigations within the run.
    let width_id = ui.scope_id().with(("grid-widths", tab_id));
    let mut widths = ui
        .data(|data| data.get_temp::<Vec<f32>>(width_id))
        .unwrap_or_default();
    if widths.len() != result.columns.len() {
        widths = default_widths(ui, result);
    }

    let mut selection = selected.to_vec();
    let mut next_anchor = anchor;
    let mut started_edit = None;
    let mut edit_commit = false;
    let mut edit_cancel = false;
    let mut temporal_pick = None;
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
    let row_count = result.rows.len();
    // Column type flags once per frame (not per cell) — avoids to_ascii_lowercase allocs.
    let col_kind: Vec<(bool, bool)> = result
        .columns
        .iter()
        .map(|column| {
            (
                is_numeric(column.type_name.as_str()),
                is_temporal(column.type_name.as_str()),
            )
        })
        .collect();
    let output = ScrollArea::both()
        .id_salt(("grid-body", tab_id))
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
                column_nullable,
                pal,
            );
            selection = rows.selected;
            next_anchor = rows.anchor;
            started_edit = rows.started_edit;
            edit_commit = rows.edit_commit;
            edit_cancel = rows.edit_cancel;
            temporal_pick = rows.temporal_pick;
            extend_sheet(ui, &widths, viewport.height(), row_count, pal);
        });

    // With rubber-band off, clamped == drawn offset. Keep header X in lockstep.
    let scroll_x = output.state.clamped_offset().x;
    debug_assert!(
        (scroll_x - output.state.unclamped_offset().x).abs() < 0.5,
        "grid body overscrolled; header would desync"
    );
    let header_clicked = paint_header(
        ui,
        header_rect,
        tab_id,
        result,
        &mut widths,
        scroll_x,
        sort,
        pal,
    );

    ui.data_mut(|data| data.insert_temp(width_id, widths));
    GridOutput {
        selected: selection,
        anchor: next_anchor,
        header_clicked,
        started_edit,
        edit_commit,
        edit_cancel,
        temporal_pick,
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
) -> Option<String> {
    let mut painter = ui.painter().clone();
    painter.shrink_clip_rect(header_rect);
    painter.rect_filled(header_rect, CornerRadius::ZERO, pal.header);
    painter.hline(
        header_rect.x_range(),
        header_rect.bottom(),
        Stroke::new(1.0, pal.grid_line),
    );

    let columns_clip = header_rect;
    painter.shrink_clip_rect(columns_clip);
    let mut x = columns_clip.min.x - scroll_x;
    let mut header_clicked = None;
    for (index, column) in result.columns.iter().enumerate() {
        let width = widths.get(index).copied().unwrap_or(120.0);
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
            (width - CELL_PAD_X * 2.0).max(8.0),
            false,
        ));
        text_painter.galley(
            rect.left_center() + egui::vec2(CELL_PAD_X, -galley.size().y * 0.5),
            galley,
            pal.text,
        );

        let handle = Rect::from_min_max(
            egui::pos2(rect.max.x - 4.0, rect.min.y),
            egui::pos2(rect.max.x + 3.0, rect.max.y),
        )
        .intersect(columns_clip);
        let response = ui.interact(
            handle,
            ui.scope_id().with(("resize", tab_id, index)),
            Sense::click_and_drag(),
        );
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeColumn);
        }
        if response.double_clicked() {
            if let Some(slot) = widths.get_mut(index) {
                *slot = fit_width(ui, result, index);
            }
        } else if response.dragged() {
            if let Some(slot) = widths.get_mut(index) {
                *slot = (*slot + response.drag_delta().x).clamp(COL_MIN, COL_DRAG_MAX);
            }
        }
        let click_rect = Rect::from_min_max(
            rect.min,
            egui::pos2((rect.right() - 7.0).max(rect.left()), rect.max.y),
        )
        .intersect(columns_clip);
        let response = ui.interact(
            click_rect,
            ui.scope_id().with(("col-head", tab_id, index)),
            Sense::click(),
        );
        if response.clicked() {
            header_clicked = Some(column.name.clone());
        }
        if !column.type_name.is_empty() {
            response.on_hover_text(&column.type_name);
        }
        x += width;
    }
    // Draw separators last so row/header fills never cover them, aligned with
    // the resize handles at each column's right edge.
    paint_column_separators(
        &painter,
        columns_clip.min.x - scroll_x,
        header_rect.y_range(),
        widths,
        Stroke::new(1.0, pal.grid_line),
    );
    header_clicked
}

/// Thin vertical rules at each column boundary (same x as the resize handles).
fn paint_column_separators(
    painter: &egui::Painter,
    origin_x: f32,
    y_range: Rangef,
    widths: &[f32],
    stroke: Stroke,
) {
    let mut x = origin_x;
    for width in widths {
        x += *width;
        painter.vline(x, y_range, stroke);
    }
}

fn extend_sheet(
    ui: &mut egui::Ui,
    widths: &[f32],
    viewport_h: f32,
    row_count: usize,
    pal: Palette,
) {
    let used = row_count as f32 * theme::ROW_H;
    let extra = viewport_h - used;
    if extra < 2.0 {
        return;
    }
    let total = widths.iter().sum::<f32>();
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(total.max(ui.available_width()), extra),
        Sense::hover(),
    );
    paint_column_separators(
        ui.painter(),
        rect.min.x,
        rect.y_range(),
        widths,
        Stroke::new(1.0, pal.grid_line),
    );
}

fn default_widths(ui: &egui::Ui, result: &ResultSet) -> Vec<f32> {
    result
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| measure_column(ui, result, column, index, COL_AUTO_MAX, true))
        .collect()
}

fn fit_width(ui: &egui::Ui, result: &ResultSet, index: usize) -> f32 {
    let Some(column) = result.columns.get(index) else {
        return 120.0;
    };
    measure_column(ui, result, column, index, COL_FIT_MAX, false)
}

fn measure_column(
    ui: &egui::Ui,
    result: &ResultSet,
    column: &ColumnInfo,
    index: usize,
    max: f32,
    short_sample: bool,
) -> f32 {
    let header = ui
        .painter()
        .layout_no_wrap(column.name.clone(), theme::semi(12.0), Color32::WHITE)
        .size()
        .x;
    let font = FontId::monospace(12.0);
    let sample = result
        .rows
        .iter()
        .take(if short_sample { 12 } else { 64 })
        .filter_map(|row| row.get(index))
        .map(|cell| match cell {
            CellValue::Null => {
                ui.painter()
                    .layout_no_wrap("NULL".into(), FontId::monospace(11.0), Color32::WHITE)
                    .size()
                    .x
            }
            CellValue::Text(text) => {
                let shown: String = if short_sample {
                    text.chars().take(28).collect()
                } else {
                    text.chars().take(80).collect()
                };
                let w = ui
                    .painter()
                    .layout_no_wrap(shown, font.clone(), Color32::WHITE)
                    .size()
                    .x;
                if is_temporal(&column.type_name) {
                    w + TEMPORAL_CHEVRON
                } else {
                    w
                }
            }
        })
        .fold(0.0, f32::max);
    (header.max(sample) + CELL_PAD_X * 2.0).clamp(COL_MIN, max)
}

struct RowPick {
    selected: Vec<usize>,
    anchor: usize,
    started_edit: Option<(usize, usize, String)>,
    edit_commit: bool,
    edit_cancel: bool,
    temporal_pick: Option<TemporalPick>,
}

fn body_rows(
    ui: &mut egui::Ui,
    tab_id: u64,
    result: &ResultSet,
    widths: &[f32],
    col_kind: &[(bool, bool)],
    viewport: Rect,
    selected: &[usize],
    anchor: usize,
    dirty: &HashSet<(usize, usize)>,
    overlay: &HashMap<(usize, usize), CellValue>,
    mut edit: Option<&mut GridEdit>,
    editable: bool,
    column_nullable: &[bool],
    pal: Palette,
) -> RowPick {
    let total = widths.iter().sum::<f32>();
    let mut pick = RowPick {
        selected: selected.to_vec(),
        anchor,
        started_edit: None,
        edit_commit: false,
        edit_cancel: false,
            temporal_pick: None,
    };
    if result.rows.is_empty() {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(total.max(160.0), 36.0), Sense::hover());
        ui.painter().text(
            rect.left_center() + egui::vec2(12.0, 0.0),
            Align2::LEFT_CENTER,
            "No rows",
            theme::ui(12.5),
            pal.text_faint,
        );
        return pick;
    }

    // Visible row range in content coordinates (viewport is already scrolled).
    let row_h = theme::ROW_H;
    let n_rows = result.rows.len();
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
        ui.allocate_exact_size(
            egui::vec2(total, first_row as f32 * row_h),
            Sense::hover(),
        );
    }

    let mods = ui.input(|input| input.modifiers);
    let pointer = ui.input(|input| input.pointer.interact_pos());
    let selected_set: HashSet<usize> = selected.iter().copied().collect();
    for row_index in first_row..last_row {
        let row = &result.rows[row_index];
        // One interact per row — per-cell Sense::click was the main hover/scroll cost
        // on tiny tables (N_cols widgets × every frame while the pointer moves).
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(total, row_h), Sense::click());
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
        ui.painter().hline(
            Rangef::new(rect.left(), rect.right()),
            rect.bottom() - 0.5,
            Stroke::new(1.0, pal.grid_line),
        );
        paint_column_separators(
            ui.painter(),
            rect.min.x,
            rect.y_range(),
            widths,
            Stroke::new(1.0, pal.grid_line),
        );

        let pointer_col = pointer.and_then(|pos| {
            if !rect.contains(pos) {
                return None;
            }
            column_at_x(widths, pos.x - rect.min.x)
        });

        let mut x = rect.min.x + x_before;
        for col_index in first_col..last_col {
            let width = widths[col_index];
            let cell_rect =
                Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(width, row_h));
            let key = (row_index, col_index);
            let shown = overlay.get(&key).or_else(|| row.get(col_index));
            let cell = shown.unwrap_or(&CellValue::Null);
            let (numeric, temporal) = col_kind.get(col_index).copied().unwrap_or((false, false));
            let editing = edit
                .as_ref()
                .is_some_and(|edit| edit.row == row_index && edit.column == col_index);
            if dirty.contains(&key) || editing {
                ui.painter().rect_stroke(
                    cell_rect.shrink(1.0),
                    CornerRadius::same(3),
                    Stroke::new(1.0, pal.accent),
                    StrokeKind::Inside,
                );
            }
            if editing {
                if let Some(edit) = edit.as_mut() {
                    let mut child = ui.new_child(
                        UiBuilder::new().max_rect(cell_rect.shrink2(egui::vec2(4.0, 3.0))),
                    );
                    let field = child.add(
                        egui::TextEdit::singleline(&mut edit.text)
                            .font(egui::FontId::monospace(12.0))
                            .desired_width(cell_rect.width() - 8.0)
                            .id(child.make_persistent_id((
                                "grid-edit",
                                tab_id,
                                row_index,
                                col_index,
                            ))),
                    );
                    if edit.focus {
                        field.request_focus();
                        edit.focus = false;
                    }
                    if child.input(|input| input.key_pressed(egui::Key::Escape)) {
                        pick.edit_cancel = true;
                    } else if field.lost_focus() {
                        pick.edit_commit = true;
                    }
                }
            } else {
                paint_cell(ui, cell_rect, cell, numeric, temporal, pal);
                if temporal {
                    let menu_id = ui.scope_id().with((
                        "temporal-menu",
                        tab_id,
                        row_index,
                        col_index,
                    ));
                    let menu_open = egui::Popup::is_id_open(ui.ctx(), menu_id);
                    let chevron = paint_temporal_chevron(
                        ui,
                        cell_rect,
                        tab_id,
                        row_index,
                        col_index,
                        pal,
                        response.hovered() || menu_open,
                    );
                    let text = match cell {
                        CellValue::Null => String::new(),
                        CellValue::Text(text) => text.clone(),
                    };
                    let type_name = result
                        .columns
                        .get(col_index)
                        .map(|column| column.type_name.clone())
                        .unwrap_or_default();
                    let nullable = column_nullable.get(col_index).copied().unwrap_or(true);
                    egui::Popup::menu(&chevron)
                        .id(menu_id)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                        .align(egui::RectAlign::BOTTOM_END)
                        .gap(2.0)
                        .width(168.0)
                        .show(|ui| {
                            ui.set_min_width(156.0);
                            ui.spacing_mut().item_spacing.y = 1.0;
                            if temporal_menu_row(ui, "NULL", editable && nullable) {
                                pick.temporal_pick = Some(TemporalPick::Null {
                                    row: row_index,
                                    column: col_index,
                                });
                            }
                            if temporal_menu_row(ui, "DEFAULT", editable) {
                                pick.temporal_pick = Some(TemporalPick::Default {
                                    row: row_index,
                                    column: col_index,
                                });
                            }
                            if temporal_menu_row(ui, "NOW()", editable) {
                                pick.temporal_pick = Some(TemporalPick::Now {
                                    row: row_index,
                                    column: col_index,
                                });
                            }
                            ui.separator();
                            if temporal_menu_row(ui, "Date Picker…", editable) {
                                pick.temporal_pick = Some(TemporalPick::DatePicker {
                                    row: row_index,
                                    column: col_index,
                                    anchor: cell_rect,
                                    text: text.clone(),
                                    type_name: type_name.clone(),
                                });
                            }
                            if temporal_menu_row(ui, "Manual input…", editable) {
                                pick.temporal_pick = Some(TemporalPick::Manual {
                                    row: row_index,
                                    column: col_index,
                                    text: text.clone(),
                                });
                            }
                        });
                }
                let open_editor = editable
                    && response.double_clicked()
                    && pointer_col == Some(col_index)
                    && pick.temporal_pick.is_none();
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

        // Chevron / menu clicks must not replace the current row selection.
        let menu_consumed = pick.temporal_pick.is_some() || pick.started_edit.is_some();
        if response.clicked() && !menu_consumed {
            let on_chevron = pointer.is_some_and(|pos| {
                let mut x = rect.min.x + x_before;
                for col_index in first_col..last_col {
                    let width = widths[col_index];
                    let cell_rect =
                        Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(width, row_h));
                    if col_kind.get(col_index).is_some_and(|(_, temporal)| *temporal)
                        && temporal_chevron_rect(cell_rect).contains(pos)
                    {
                        return true;
                    }
                    x += width;
                }
                false
            });
            if !on_chevron {
                let (rows, next_anchor) = click_selection(selected, anchor, row_index, mods);
                pick.selected = rows;
                pick.anchor = next_anchor;
            }
        }
    }

    let after = n_rows.saturating_sub(last_row);
    if after > 0 {
        ui.allocate_exact_size(egui::vec2(total, after as f32 * row_h), Sense::hover());
    }
    pick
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
    temporal: bool,
    pal: Palette,
) {
    let chevron_reserve = if temporal { TEMPORAL_CHEVRON } else { 0.0 };
    let text_rect = Rect::from_min_max(
        egui::pos2(rect.min.x + CELL_PAD_X, rect.min.y),
        egui::pos2((rect.max.x - CELL_PAD_X - chevron_reserve).max(rect.min.x + CELL_PAD_X), rect.max.y),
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
            let galley = painter.layout_job(truncate_job(
                text,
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

fn temporal_chevron_rect(cell: Rect) -> Rect {
    Rect::from_min_max(
        egui::pos2(cell.max.x - TEMPORAL_CHEVRON - 2.0, cell.min.y),
        egui::pos2(cell.max.x - 2.0, cell.max.y),
    )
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
        Sense::click(),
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
    response.on_hover_text("Date / time value")
}

fn temporal_menu_row(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let pal = theme::palette(ui.visuals().dark_mode);
    let width = ui.available_width().max(140.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 26.0), sense);
    let hot = enabled && response.hovered();
    if hot {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), pal.accent);
    }
    let color = if !enabled {
        pal.text_faint
    } else if hot {
        Color32::WHITE
    } else {
        pal.text
    };
    ui.painter().text(
        rect.left_center() + egui::vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::ui(12.5),
        color,
    );
    enabled && response.clicked()
}

fn is_temporal(type_name: &str) -> bool {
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
}
