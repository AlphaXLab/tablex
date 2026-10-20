//! Compact result grid: sticky header, resizable columns, zebra rows, and
//! row selection for the inspector.

use std::collections::{HashMap, HashSet};

use eframe::egui::scroll_area::ScrollBarVisibility;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Rangef, Rect, ScrollArea,
    Sense, Stroke, StrokeKind, TextFormat, UiBuilder,
};
use tablex_core::{CellValue, ResultSet};

use crate::theme::{self, Palette};

pub struct GridEdit {
    pub tab_id: u64,
    pub row: usize,
    pub column: usize,
    pub text: String,
    /// Grab the caret on the frame the edit opens.
    pub focus: bool,
}

pub struct GridOutput {
    pub selected: Vec<usize>,
    pub anchor: usize,
    pub header_clicked: Option<String>,
    /// Double-click started an edit on this cell.
    pub started_edit: Option<(usize, usize, String)>,
    pub edit_commit: bool,
    pub edit_cancel: bool,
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
        };
    }

    ui.painter()
        .rect_filled(body_rect, CornerRadius::ZERO, pal.canvas);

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
    let mut body_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(body_rect)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    body_ui.shrink_clip_rect(body_rect);
    let row_count = result.rows.len();
    let output = ScrollArea::both()
        .id_salt(("grid-body", tab_id))
        .auto_shrink([false, false])
        .max_height(body_rect.height())
        .min_scrolled_height(body_rect.height())
        .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
        .show_viewport(&mut body_ui, |ui, viewport| {
            let rows = body_rows(
                ui,
                tab_id,
                result,
                &widths,
                selected,
                anchor,
                dirty,
                overlay,
                edit,
                editable,
                pal,
            );
            selection = rows.selected;
            next_anchor = rows.anchor;
            started_edit = rows.started_edit;
            edit_commit = rows.edit_commit;
            edit_cancel = rows.edit_cancel;
            extend_sheet(ui, &widths, viewport.height(), row_count, pal);
        });

    let header_clicked = paint_header(
        ui,
        header_rect,
        tab_id,
        result,
        &mut widths,
        output.state.clamped_offset().x,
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
        text_painter.shrink_clip_rect(rect.shrink2(egui::vec2(8.0, 0.0)));
        text_painter.text(
            rect.left_center() + egui::vec2(8.0, 0.0),
            Align2::LEFT_CENTER,
            format!("{}{mark}", column.name),
            theme::ui(12.0),
            pal.text,
        );
        painter.vline(
            rect.right(),
            rect.y_range().intersection(header_rect.y_range()),
            Stroke::new(1.0, pal.grid_line),
        );

        let handle = Rect::from_min_max(
            egui::pos2(rect.max.x - 4.0, rect.min.y),
            egui::pos2(rect.max.x + 3.0, rect.max.y),
        )
        .intersect(columns_clip);
        let response = ui.interact(
            handle,
            ui.scope_id().with(("resize", tab_id, index)),
            Sense::drag(),
        );
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeColumn);
        }
        if response.dragged() {
            if let Some(slot) = widths.get_mut(index) {
                *slot = (*slot + response.drag_delta().x).clamp(64.0, 640.0);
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
    header_clicked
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
    let stroke = Stroke::new(1.0, pal.grid_line);
    let mut x = rect.min.x;
    for width in widths {
        x += *width;
        ui.painter().vline(x, rect.y_range(), stroke);
    }
}

fn default_widths(ui: &egui::Ui, result: &ResultSet) -> Vec<f32> {
    let font = FontId::monospace(12.0);
    result
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let header = ui
                .painter()
                .layout_no_wrap(column.name.clone(), theme::semi(12.0), Color32::WHITE)
                .size()
                .x;
            let sample = result
                .rows
                .iter()
                .take(8)
                .filter_map(|row| row.get(index))
                .map(|cell| match cell {
                    CellValue::Null => 36.0,
                    CellValue::Text(text) => {
                        let shown: String = text.chars().take(48).collect();
                        ui.painter()
                            .layout_no_wrap(shown, font.clone(), Color32::WHITE)
                            .size()
                            .x
                    }
                })
                .fold(0.0, f32::max);
            (header.max(sample) + 28.0).clamp(88.0, 280.0)
        })
        .collect()
}

struct RowPick {
    selected: Vec<usize>,
    anchor: usize,
    started_edit: Option<(usize, usize, String)>,
    edit_commit: bool,
    edit_cancel: bool,
}

fn body_rows(
    ui: &mut egui::Ui,
    tab_id: u64,
    result: &ResultSet,
    widths: &[f32],
    selected: &[usize],
    anchor: usize,
    dirty: &HashSet<(usize, usize)>,
    overlay: &HashMap<(usize, usize), CellValue>,
    mut edit: Option<&mut GridEdit>,
    editable: bool,
    pal: Palette,
) -> RowPick {
    let total = widths.iter().sum::<f32>();
    let mut pick = RowPick {
        selected: selected.to_vec(),
        anchor,
        started_edit: None,
        edit_commit: false,
        edit_cancel: false,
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

    let mods = ui.input(|input| input.modifiers);
    for (row_index, row) in result.rows.iter().enumerate() {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(total, theme::ROW_H), Sense::hover());
        let on = selected.contains(&row_index);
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

        let mut x = rect.min.x;
        for (col_index, width) in widths.iter().copied().enumerate() {
            let cell_rect =
                Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(width, theme::ROW_H));
            let key = (row_index, col_index);
            let shown = overlay.get(&key).or_else(|| row.get(col_index));
            let cell = shown.unwrap_or(&CellValue::Null);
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
                paint_cell(ui, cell_rect, cell, pal);
                let hit = ui.interact(
                    cell_rect,
                    ui.scope_id().with(("cell", tab_id, row_index, col_index)),
                    Sense::click(),
                );
                if hit.double_clicked() && editable {
                    let text = match cell {
                        CellValue::Null => String::new(),
                        CellValue::Text(text) => text.clone(),
                    };
                    pick.started_edit = Some((row_index, col_index, text));
                } else if hit.clicked() {
                    let (rows, next_anchor) = click_selection(selected, anchor, row_index, mods);
                    pick.selected = rows;
                    pick.anchor = next_anchor;
                }
            }
            x += width;
        }
    }
    pick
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

fn paint_cell(ui: &egui::Ui, rect: Rect, cell: &CellValue, pal: Palette) {
    let text_rect = rect.shrink2(egui::vec2(8.0, 0.0));
    let mut painter = ui.painter().clone();
    // Intersect with the scroll viewport. Replacing the clip lets a scrolled
    // row paint over the header and the toolbar.
    painter.shrink_clip_rect(rect);
    painter.shrink_clip_rect(text_rect);
    match cell {
        CellValue::Null => {
            let mut job = egui::text::LayoutJob::default();
            job.append(
                "NULL",
                0.0,
                TextFormat {
                    font_id: FontId::monospace(12.0),
                    italics: true,
                    color: pal.text_faint,
                    ..Default::default()
                },
            );
            let galley = painter.layout_job(job);
            paint_galley_in_row(&painter, rect, text_rect.left(), galley, pal.text_faint);
        }
        CellValue::Text(text) => {
            let shown: String = if text.chars().count() > 240 {
                text.chars().take(240).collect::<String>() + "…"
            } else {
                text.clone()
            };
            let galley = painter.layout_no_wrap(shown, FontId::monospace(12.0), pal.text);
            paint_galley_in_row(&painter, rect, text_rect.left(), galley, pal.text);
        }
    }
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
