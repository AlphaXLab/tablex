//! Compact result grid: sticky header, resizable columns, zebra rows, and
//! row selection for the inspector.

use eframe::egui::scroll_area::ScrollBarVisibility;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Layout, Rangef, Rect, ScrollArea,
    Sense, Stroke, TextFormat, UiBuilder,
};
use tablex_core::{CellValue, ResultSet};

use crate::theme::{self, Palette};

const INDEX_W: f32 = 46.0;

pub struct GridOutput {
    pub selected: Option<usize>,
    pub header_clicked: Option<String>,
}

pub fn data_grid(
    ui: &mut egui::Ui,
    tab_id: u64,
    result: &ResultSet,
    selected: Option<usize>,
    sort: Option<(&str, bool)>,
) -> GridOutput {
    let pal = theme::palette(ui.visuals().dark_mode);
    if result.columns.is_empty() && result.rows.is_empty() {
        ui.label(
            egui::RichText::new("No rows")
                .color(pal.text_faint)
                .size(12.5),
        );
        return GridOutput {
            selected,
            header_clicked: None,
        };
    }

    // The caller sizes this `Ui` with an explicit rect. `max_rect` is that rect;
    // `available_rect_before_wrap` can come back short after nested panels.
    let max_rect = ui.max_rect();
    let avail = ui.available_rect_before_wrap();
    let area = if max_rect.height() >= avail.height() {
        max_rect
    } else {
        avail
    };
    let header_rect = Rect::from_min_size(area.min, egui::vec2(area.width(), theme::HEADER_H));
    let body_rect = Rect::from_min_max(egui::pos2(area.min.x, header_rect.max.y), area.max);
    if header_rect.width() < 2.0 || body_rect.height() < 2.0 {
        return GridOutput {
            selected,
            header_clicked: None,
        };
    }

    ui.painter()
        .rect_filled(header_rect, CornerRadius::ZERO, pal.header);
    ui.painter()
        .rect_filled(body_rect, CornerRadius::ZERO, pal.canvas);
    ui.painter().hline(
        header_rect.x_range(),
        header_rect.bottom(),
        Stroke::new(1.0, pal.grid_line),
    );

    let width_id = ui.scope_id().with(("grid-widths", tab_id));
    let mut widths = ui
        .data(|data| data.get_temp::<Vec<f32>>(width_id))
        .unwrap_or_default();
    if widths.len() != result.columns.len() {
        widths = default_widths(ui, result);
    }

    let mut selection = selected;
    let mut body_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(body_rect)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    body_ui.set_clip_rect(body_rect);
    let row_count = result.rows.len();
    let output = ScrollArea::both()
        .id_salt(("grid-body", tab_id))
        .auto_shrink([false, false])
        .max_height(body_rect.height())
        .min_scrolled_height(body_rect.height())
        .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
        .show_viewport(&mut body_ui, |ui, viewport| {
            selection = body_rows(ui, tab_id, result, &widths, selected, pal);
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
        header_clicked,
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
    painter.set_clip_rect(header_rect);

    let index_rect = Rect::from_min_size(header_rect.min, egui::vec2(INDEX_W, theme::HEADER_H));
    painter.rect_filled(index_rect, CornerRadius::ZERO, pal.header);
    painter.text(
        index_rect.left_center() + egui::vec2(10.0, 0.0),
        Align2::LEFT_CENTER,
        "#",
        theme::semi(11.0),
        pal.text_faint,
    );
    painter.vline(
        index_rect.right(),
        index_rect.y_range(),
        Stroke::new(1.0, pal.grid_line),
    );

    let columns_clip = Rect::from_min_max(
        egui::pos2(index_rect.right(), header_rect.min.y),
        header_rect.max,
    );
    painter.set_clip_rect(columns_clip);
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
        text_painter.set_clip_rect(rect.intersect(columns_clip).shrink2(egui::vec2(8.0, 0.0)));
        text_painter.text(
            rect.left_center() + egui::vec2(8.0, 0.0),
            Align2::LEFT_CENTER,
            format!("{}{mark}", column.name),
            theme::semi(12.0),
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
    let total = INDEX_W + widths.iter().sum::<f32>();
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(total.max(ui.available_width()), extra),
        Sense::hover(),
    );
    let stroke = Stroke::new(1.0, pal.grid_line);
    ui.painter()
        .vline(rect.min.x + INDEX_W, rect.y_range(), stroke);
    let mut x = rect.min.x + INDEX_W;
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

fn body_rows(
    ui: &mut egui::Ui,
    tab_id: u64,
    result: &ResultSet,
    widths: &[f32],
    selected: Option<usize>,
    pal: Palette,
) -> Option<usize> {
    let total = INDEX_W + widths.iter().sum::<f32>();
    let mut selection = selected;
    if result.rows.is_empty() {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(total.max(160.0), 36.0), Sense::hover());
        ui.painter().text(
            rect.left_center() + egui::vec2(12.0, 0.0),
            Align2::LEFT_CENTER,
            "No rows",
            theme::ui(12.5),
            pal.text_faint,
        );
        return selection;
    }

    for (row_index, row) in result.rows.iter().enumerate() {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(total, theme::ROW_H), Sense::click());
        let bg = if selected == Some(row_index) {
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

        let index_rect = Rect::from_min_size(rect.min, egui::vec2(INDEX_W, theme::ROW_H));
        ui.painter().text(
            index_rect.left_center() + egui::vec2(10.0, 0.0),
            Align2::LEFT_CENTER,
            format!("{}", row_index + 1),
            FontId::monospace(11.0),
            pal.text_faint,
        );

        let mut x = rect.min.x + INDEX_W;
        for (col_index, width) in widths.iter().copied().enumerate() {
            let cell_rect =
                Rect::from_min_size(egui::pos2(x, rect.min.y), egui::vec2(width, theme::ROW_H));
            let cell = row.get(col_index).unwrap_or(&CellValue::Null);
            paint_cell(ui, cell_rect, cell, pal);
            x += width;
        }
        if response.clicked() {
            selection = Some(row_index);
        }
        let _ = tab_id;
    }
    selection
}

fn paint_cell(ui: &egui::Ui, rect: Rect, cell: &CellValue, pal: Palette) {
    let text_rect = rect.shrink2(egui::vec2(8.0, 1.0));
    let mut painter = ui.painter().clone();
    painter.set_clip_rect(text_rect);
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
            let pos = egui::pos2(text_rect.left(), rect.center().y - galley.size().y * 0.5);
            painter.galley(pos, galley, pal.text_faint);
        }
        CellValue::Text(text) => {
            let shown: String = if text.chars().count() > 240 {
                text.chars().take(240).collect::<String>() + "…"
            } else {
                text.clone()
            };
            painter.text(
                text_rect.left_center(),
                Align2::LEFT_CENTER,
                shown,
                FontId::monospace(12.0),
                pal.text,
            );
        }
    }
}
