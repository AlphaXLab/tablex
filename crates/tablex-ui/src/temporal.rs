//! Parse / format temporal cell values and the date-picker popover.
//!
//! Preserves fractional seconds and timezone offsets from the source text so a
//! `timestamptz` like `2025-04-22 02:50:27.724123+00` round-trips cleanly.

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Order, Rect, Sense, Stroke,
};

use crate::theme::{self, Palette};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemporalParts {
    pub date: Option<NaiveDate>,
    pub time: Option<NaiveTime>,
    /// Digits after the decimal point in the source (`724` → 3).
    pub frac_digits: u8,
    /// Trailing offset / zone text, including a leading sign or `Z` (`+00`, `+00:00`, `Z`).
    pub tz: String,
    pub has_date: bool,
    pub has_time: bool,
}

impl Default for TemporalParts {
    fn default() -> Self {
        let now = Local::now().naive_local();
        Self {
            date: Some(now.date()),
            time: Some(NaiveTime::from_hms_opt(0, 0, 0).unwrap_or(now.time())),
            frac_digits: 0,
            tz: String::new(),
            has_date: true,
            has_time: true,
        }
    }
}

/// Classify a SQL type name into date / time / timestamp(+tz) shape.
pub fn temporal_shape(type_name: &str) -> (bool, bool) {
    let lower = type_name.to_ascii_lowercase();
    let has_date = lower.contains("date") || lower.contains("timestamp");
    let has_time = lower.contains("time");
    if has_date && has_time {
        (true, true)
    } else if lower.contains("timestamp") {
        (true, true)
    } else if lower.starts_with("date") && !lower.contains("time") {
        (true, false)
    } else if lower.contains("time") && !lower.contains("date") && !lower.contains("stamp") {
        (false, true)
    } else {
        (has_date || !has_time, has_time || has_date)
    }
}

pub fn parse_temporal(raw: &str, type_name: &str) -> TemporalParts {
    let (want_date, want_time) = temporal_shape(type_name);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        let mut parts = TemporalParts::default();
        parts.has_date = want_date;
        parts.has_time = want_time;
        if !want_date {
            parts.date = None;
        }
        if !want_time {
            parts.time = None;
            parts.frac_digits = 0;
        }
        return parts;
    }

    let (body, tz) = split_tz(trimmed);
    let frac_digits = count_frac_digits(body);
    let normalized = body.replace('T', " ");

    let mut parts = TemporalParts {
        date: None,
        time: None,
        frac_digits,
        tz,
        has_date: want_date,
        has_time: want_time,
    };

    if let Ok(dt) = NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M:%S%.f")
        .or_else(|_| NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M:%S"))
        .or_else(|_| NaiveDateTime::parse_from_str(&normalized, "%Y-%m-%d %H:%M"))
    {
        parts.date = Some(dt.date());
        parts.time = Some(dt.time());
        parts.has_date = true;
        parts.has_time = true;
        return parts;
    }
    if let Ok(date) = NaiveDate::parse_from_str(&normalized, "%Y-%m-%d") {
        parts.date = Some(date);
        parts.has_date = true;
        parts.has_time = want_time;
        if want_time {
            parts.time = NaiveTime::from_hms_opt(0, 0, 0);
        }
        return parts;
    }
    if let Ok(time) = NaiveTime::parse_from_str(&normalized, "%H:%M:%S%.f")
        .or_else(|_| NaiveTime::parse_from_str(&normalized, "%H:%M:%S"))
        .or_else(|_| NaiveTime::parse_from_str(&normalized, "%H:%M"))
    {
        parts.time = Some(time);
        parts.has_time = true;
        parts.has_date = want_date;
        if want_date {
            parts.date = Some(Local::now().date_naive());
        }
        return parts;
    }

    let mut fallback = TemporalParts::default();
    fallback.has_date = want_date;
    fallback.has_time = want_time;
    fallback.tz = parts.tz;
    if !want_date {
        fallback.date = None;
    }
    if !want_time {
        fallback.time = None;
        fallback.frac_digits = 0;
    }
    fallback
}

pub fn format_temporal(parts: &TemporalParts) -> String {
    let mut out = String::new();
    if parts.has_date {
        if let Some(date) = parts.date {
            out.push_str(&date.format("%Y-%m-%d").to_string());
        }
    }
    if parts.has_time {
        if let Some(time) = parts.time {
            if !out.is_empty() {
                out.push(' ');
            }
            let base = format!(
                "{:02}:{:02}:{:02}",
                time.hour(),
                time.minute(),
                time.second()
            );
            out.push_str(&base);
            if parts.frac_digits > 0 {
                let nanos = time.nanosecond();
                let scale = 10u32.pow(9u32.saturating_sub(parts.frac_digits as u32));
                let frac = nanos / scale.max(1);
                out.push('.');
                out.push_str(&format!(
                    "{:0width$}",
                    frac,
                    width = parts.frac_digits as usize
                ));
            }
        }
    }
    if !parts.tz.is_empty() {
        out.push_str(&parts.tz);
    }
    out
}

fn split_tz(raw: &str) -> (&str, String) {
    if let Some(body) = raw.strip_suffix('Z').or_else(|| raw.strip_suffix('z')) {
        return (body.trim_end(), "Z".into());
    }
    // ...+HH / +HH:MM / -HHMM at the end
    let bytes = raw.as_bytes();
    for i in (1..bytes.len()).rev() {
        let c = bytes[i] as char;
        if c == '+' || (c == '-' && i > 10) {
            let (body, tz) = raw.split_at(i);
            if tz.len() >= 3 && tz[1..].chars().all(|ch| ch.is_ascii_digit() || ch == ':') {
                return (body.trim_end(), tz.to_string());
            }
        }
    }
    (raw, String::new())
}

fn count_frac_digits(body: &str) -> u8 {
    let Some(dot) = body.find('.') else {
        return 0;
    };
    body[dot + 1..]
        .chars()
        .take_while(|ch| ch.is_ascii_digit())
        .count()
        .min(9) as u8
}

#[derive(Clone, Debug)]
pub struct DatePickerState {
    pub tab_id: u64,
    pub row: usize,
    pub column: usize,
    #[allow(dead_code)]
    pub type_name: String,
    pub parts: TemporalParts,
    pub anchor: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatePickerOutcome {
    None,
    Cancel,
    Ok,
}

/// Day cell size — seven of these define the popover content width.
const DAY_W: f32 = 32.0;
const DAY_H: f32 = 26.0;
const DAY_LABEL_H: f32 = 18.0;
/// Shrink-wrapped content width: calendar grid only (no gaps between day cells).
const PICKER_CONTENT_W: f32 = DAY_W * 7.0;
const PICKER_PAD: f32 = 10.0;

fn lock_picker_width(ui: &mut egui::Ui) {
    // Pin min == max so right_to_left / hover cannot grow the frame across frames.
    ui.set_min_width(PICKER_CONTENT_W);
    ui.set_max_width(PICKER_CONTENT_W);
    ui.set_width(PICKER_CONTENT_W);
}

#[cfg(test)]
thread_local! {
    static LAST_PICKER_WIDTH: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// Paint a small calendar + optional time editor near `state.anchor`.
pub fn show_date_picker(ui: &mut egui::Ui, state: &mut DatePickerState) -> DatePickerOutcome {
    let pal = theme::palette(ui.visuals().dark_mode);
    let mut outcome = DatePickerOutcome::None;
    let id = ui
        .scope_id()
        .with(("date-picker", state.tab_id, state.row, state.column));
    let screen = ui.ctx().content_rect();
    // Shrink-wrap to the calendar grid. Without an explicit default_size, Area uses
    // Spacing::default_area_size (600×400), and right_to_left rows stretch to that.
    let outer_w = PICKER_CONTENT_W + PICKER_PAD * 2.0;
    let outer_h = if state.parts.has_time { 300.0 } else { 240.0 };
    let mut pos = egui::pos2(state.anchor.left(), state.anchor.bottom() + 4.0);
    if pos.x + outer_w > screen.right() {
        pos.x = (screen.right() - outer_w - 8.0).max(screen.left() + 8.0);
    }
    if pos.y + outer_h > screen.bottom() {
        pos.y = (state.anchor.top() - outer_h - 4.0).max(screen.top() + 8.0);
    }

    let area = egui::Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(pos)
        .default_size(egui::vec2(outer_w, outer_h))
        .constrain_to(screen)
        .show(ui.ctx(), |ui| {
            // Area itself must not offer spare horizontal room to children.
            ui.set_min_width(outer_w);
            ui.set_max_width(outer_w);
            ui.set_width(outer_w);
            Frame::popup(ui.style())
                .inner_margin(Margin::same(PICKER_PAD as i8))
                .corner_radius(CornerRadius::ZERO)
                .stroke(Stroke::new(1.0, pal.separator))
                .fill(pal.elevated)
                .show(ui, |ui| {
                    lock_picker_width(ui);
                    ui.spacing_mut().item_spacing = egui::vec2(0.0, 4.0);
                    if state.parts.has_date {
                        calendar_ui(ui, state, pal);
                    }
                    if state.parts.has_time {
                        time_ui(ui, state, pal);
                    }
                    if !state.parts.tz.is_empty() {
                        ui.allocate_ui_with_layout(
                            egui::vec2(PICKER_CONTENT_W, 24.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    egui::RichText::new("TZ").color(pal.text_muted).size(12.0),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.parts.tz)
                                        .desired_width(72.0)
                                        .font(egui::FontId::monospace(12.0)),
                                );
                            },
                        );
                    }
                    // Cancel left. Today and OK sit together on the right.
                    ui.allocate_ui_with_layout(
                        egui::vec2(PICKER_CONTENT_W, 28.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            if ui.button("Cancel").clicked() {
                                outcome = DatePickerOutcome::Cancel;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let ok = ui.add(
                                        egui::Button::new(
                                            egui::RichText::new("OK").color(Color32::WHITE),
                                        )
                                        .fill(pal.accent),
                                    );
                                    if ok.clicked() {
                                        outcome = DatePickerOutcome::Ok;
                                    }
                                    if ui.button("Today").clicked() {
                                        let now = Local::now();
                                        state.parts.date = Some(now.date_naive());
                                        if state.parts.has_time {
                                            state.parts.time = Some(now.time());
                                        }
                                    }
                                },
                            );
                        },
                    );
                });
        });
    #[cfg(test)]
    LAST_PICKER_WIDTH.with(|cell| cell.set(area.response.rect.width()));
    #[cfg(not(test))]
    let _ = area;

    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        outcome = DatePickerOutcome::Cancel;
    }
    outcome
}

fn calendar_ui(ui: &mut egui::Ui, state: &mut DatePickerState, pal: Palette) {
    let today = Local::now().date_naive();
    let current = state.parts.date.unwrap_or(today);
    let mut year = current.year();
    let mut month = current.month();

    ui.allocate_ui_with_layout(
        egui::vec2(PICKER_CONTENT_W, 24.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui.small_button("‹").clicked() {
                if month == 1 {
                    month = 12;
                    year -= 1;
                } else {
                    month -= 1;
                }
                if let Some(date) = NaiveDate::from_ymd_opt(year, month, 1) {
                    state.parts.date = Some(date);
                }
            }
            ui.label(
                egui::RichText::new(format!("{} {}", month_name(month), year))
                    .color(pal.text)
                    .size(13.0),
            );
            if ui.small_button("›").clicked() {
                if month == 12 {
                    month = 1;
                    year += 1;
                } else {
                    month += 1;
                }
                if let Some(date) = NaiveDate::from_ymd_opt(year, month, 1) {
                    state.parts.date = Some(date);
                }
            }
        },
    );

    let current = state.parts.date.unwrap_or(today);
    year = current.year();
    month = current.month();
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(today);
    let start_weekday = first.weekday().num_days_from_monday(); // 0=Mon
    let days_in_month = days_in_month(year, month);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for label in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(DAY_W, DAY_LABEL_H), Sense::hover());
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                theme::ui(11.0),
                pal.text_muted,
            );
        }
    });

    let mut day = 1i32 - start_weekday as i32;
    for _week in 0..6 {
        if day > days_in_month as i32 {
            break;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for _ in 0..7 {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(DAY_W, DAY_H), Sense::click());
                if day >= 1 && day <= days_in_month as i32 {
                    let selected = state.parts.date.is_some_and(|date| {
                        date.year() == year && date.month() == month && date.day() == day as u32
                    });
                    if selected {
                        ui.painter().rect_filled(
                            rect.shrink(2.0),
                            CornerRadius::ZERO,
                            pal.accent,
                        );
                    } else if response.hovered() {
                        ui.painter().rect_filled(
                            rect.shrink(2.0),
                            CornerRadius::ZERO,
                            pal.hover,
                        );
                    }
                    let color = if selected { Color32::WHITE } else { pal.text };
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        format!("{day}"),
                        theme::ui(12.0),
                        color,
                    );
                    if response.clicked() {
                        if let Some(date) = NaiveDate::from_ymd_opt(year, month, day as u32) {
                            state.parts.date = Some(date);
                        }
                    }
                }
                day += 1;
            }
        });
    }
}

fn time_ui(ui: &mut egui::Ui, state: &mut DatePickerState, pal: Palette) {
    let time = state
        .parts
        .time
        .unwrap_or_else(|| NaiveTime::from_hms_opt(0, 0, 0).unwrap());
    let mut hour = time.hour();
    let mut minute = time.minute();
    let mut second = time.second();
    ui.allocate_ui_with_layout(
        egui::vec2(PICKER_CONTENT_W, 26.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.label(egui::RichText::new("Time").color(pal.text_muted).size(12.0));
            ui.add(
                egui::DragValue::new(&mut hour)
                    .range(0..=23)
                    .prefix("")
                    .min_decimals(0),
            );
            ui.label(":");
            ui.add(
                egui::DragValue::new(&mut minute)
                    .range(0..=59)
                    .min_decimals(0),
            );
            ui.label(":");
            ui.add(
                egui::DragValue::new(&mut second)
                    .range(0..=59)
                    .min_decimals(0),
            );
            if state.parts.frac_digits > 0 {
                let nanos = time.nanosecond();
                let scale = 10u32.pow(9u32.saturating_sub(state.parts.frac_digits as u32));
                let mut frac = nanos / scale.max(1);
                let max = 10u32.pow(state.parts.frac_digits as u32) - 1;
                ui.label(".");
                ui.add(
                    egui::DragValue::new(&mut frac)
                        .range(0..=max)
                        .min_decimals(0),
                );
                let nanos = frac.saturating_mul(scale);
                state.parts.time =
                    NaiveTime::from_hms_nano_opt(hour, minute, second, nanos).or(state.parts.time);
            } else {
                state.parts.time =
                    NaiveTime::from_hms_opt(hour, minute, second).or(state.parts.time);
            }
        },
    );
}

fn month_name(month: u32) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        _ => "December",
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let first =
        NaiveDate::from_ymd_opt(year, month, 1).unwrap_or_else(|| Local::now().date_naive());
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    next.map(|d| d.signed_duration_since(first).num_days().max(28) as u32)
        .unwrap_or(30)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_content_width_matches_seven_day_cells() {
        assert!((PICKER_CONTENT_W - DAY_W * 7.0).abs() < f32::EPSILON);
        // Compact: calendar grid + padding only (~244 pt outer), not the old ~280+ stretch.
        const _: () = assert!(PICKER_CONTENT_W + PICKER_PAD * 2.0 < 260.0);
    }

    #[test]
    fn date_picker_area_does_not_grow_across_frames() {
        let ctx = egui::Context::default();
        let mut state = DatePickerState {
            tab_id: 1,
            row: 0,
            column: 0,
            type_name: "timestamp".into(),
            parts: parse_temporal("2024-06-15 12:30:45.724", "timestamp"),
            anchor: Rect::from_min_size(egui::pos2(40.0, 40.0), egui::vec2(100.0, 28.0)),
        };
        let expected = PICKER_CONTENT_W + PICKER_PAD * 2.0;
        let mut widths = Vec::new();
        for i in 0..6 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                // Nudge pointer so hover/repaint paths run without stretching layout.
                events: if i > 0 {
                    vec![egui::Event::PointerMoved(egui::pos2(50.0 + i as f32, 80.0))]
                } else {
                    vec![]
                },
                ..Default::default()
            };
            let mut full = ctx.run_ui(input, |ui| {
                let _ = show_date_picker(ui, &mut state);
            });
            full.textures_delta.clear();
            widths.push(LAST_PICKER_WIDTH.with(|cell| cell.get()));
        }
        // First frame is egui's sizing pass; stable width is what matters.
        let first = widths[1];
        assert!(
            (first - expected).abs() < 8.0,
            "picker should shrink-wrap near {expected}, got {first}; widths={widths:?}"
        );
        for w in &widths[1..] {
            assert!(
                (*w - first).abs() < 1.0,
                "picker width drifted across frames: {widths:?}"
            );
        }
    }

    #[test]
    fn parse_preserves_fractional_seconds_and_offset() {
        let parts = parse_temporal("2025-04-22 02:50:27.724123+00", "timestamptz");
        assert_eq!(parts.frac_digits, 6);
        assert_eq!(parts.tz, "+00");
        assert!(parts.has_date && parts.has_time);
        let formatted = format_temporal(&parts);
        assert!(
            formatted.starts_with("2025-04-22 02:50:27.724123"),
            "{formatted}"
        );
        assert!(formatted.ends_with("+00"), "{formatted}");
    }

    #[test]
    fn date_only_and_time_only_round_trip() {
        let date = parse_temporal("2024-06-15", "date");
        assert!(date.has_date && !date.has_time);
        assert_eq!(format_temporal(&date), "2024-06-15");

        let time = parse_temporal("12:30:45.5", "time");
        assert!(!time.has_date && time.has_time);
        assert_eq!(time.frac_digits, 1);
        assert_eq!(format_temporal(&time), "12:30:45.5");
    }

    #[test]
    fn zulu_suffix_is_kept() {
        let parts = parse_temporal("2025-01-01T00:00:00Z", "timestamp with time zone");
        assert_eq!(parts.tz, "Z");
        assert!(format_temporal(&parts).ends_with('Z'));
    }
}
