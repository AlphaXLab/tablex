//! Parse / format temporal cell values and the date-picker popover.
//!
//! Preserves fractional seconds and timezone offsets from the source text so a
//! `timestamptz` like `2025-04-22 02:50:27.724123+00` round-trips cleanly.

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use eframe::egui::{self, Align2, Color32, CornerRadius, Frame, Margin, Order, Rect, Sense, Stroke};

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

/// Paint a small calendar + optional time editor near `state.anchor`.
pub fn show_date_picker(ui: &mut egui::Ui, state: &mut DatePickerState) -> DatePickerOutcome {
    let pal = theme::palette(ui.visuals().dark_mode);
    let mut outcome = DatePickerOutcome::None;
    let id = ui.scope_id().with(("date-picker", state.tab_id, state.row, state.column));
    let screen = ui.ctx().content_rect();
    let size = egui::vec2(280.0, if state.parts.has_time { 320.0 } else { 260.0 });
    let mut pos = egui::pos2(state.anchor.left(), state.anchor.bottom() + 4.0);
    if pos.x + size.x > screen.right() {
        pos.x = (screen.right() - size.x - 8.0).max(screen.left() + 8.0);
    }
    if pos.y + size.y > screen.bottom() {
        pos.y = (state.anchor.top() - size.y - 4.0).max(screen.top() + 8.0);
    }

    let mut open = true;
    egui::Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(pos)
        .constrain_to(screen)
        .show(ui.ctx(), |ui| {
            Frame::popup(ui.style())
                .inner_margin(Margin::same(10))
                .corner_radius(CornerRadius::same(8))
                .stroke(Stroke::new(1.0, pal.separator))
                .fill(pal.elevated)
                .show(ui, |ui| {
                    ui.set_min_width(size.x - 20.0);
                    if state.parts.has_date {
                        calendar_ui(ui, state, pal);
                        ui.add_space(6.0);
                    }
                    if state.parts.has_time {
                        time_ui(ui, state, pal);
                        ui.add_space(6.0);
                    }
                    if !state.parts.tz.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("TZ")
                                    .color(pal.text_muted)
                                    .size(12.0),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut state.parts.tz)
                                    .desired_width(80.0)
                                    .font(egui::FontId::monospace(12.0)),
                            );
                        });
                        ui.add_space(4.0);
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            outcome = DatePickerOutcome::Cancel;
                            open = false;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let ok = ui.add(
                                egui::Button::new(
                                    egui::RichText::new("OK").color(Color32::WHITE),
                                )
                                .fill(pal.accent),
                            );
                            if ok.clicked() {
                                outcome = DatePickerOutcome::Ok;
                                open = false;
                            }
                        });
                    });
                });
        });

    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        outcome = DatePickerOutcome::Cancel;
    }
    let _ = open;
    outcome
}

fn calendar_ui(ui: &mut egui::Ui, state: &mut DatePickerState, pal: Palette) {
    let today = Local::now().date_naive();
    let current = state.parts.date.unwrap_or(today);
    let mut year = current.year();
    let mut month = current.month();

    ui.horizontal(|ui| {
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
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Today").clicked() {
                state.parts.date = Some(today);
            }
        });
    });

    let current = state.parts.date.unwrap_or(today);
    year = current.year();
    month = current.month();
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(today);
    let start_weekday = first.weekday().num_days_from_monday(); // 0=Mon
    let days_in_month = days_in_month(year, month);

    ui.horizontal(|ui| {
        for label in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(32.0, 18.0), Sense::hover());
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
            for _ in 0..7 {
                let (rect, response) =
                    ui.allocate_exact_size(egui::vec2(32.0, 26.0), Sense::click());
                if day >= 1 && day <= days_in_month as i32 {
                    let selected = state.parts.date.is_some_and(|date| {
                        date.year() == year && date.month() == month && date.day() == day as u32
                    });
                    if selected {
                        ui.painter()
                            .rect_filled(rect.shrink(2.0), CornerRadius::same(4), pal.accent);
                    } else if response.hovered() {
                        ui.painter()
                            .rect_filled(rect.shrink(2.0), CornerRadius::same(4), pal.hover);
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
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Time").color(pal.text_muted).size(12.0));
        ui.add(egui::DragValue::new(&mut hour).range(0..=23).prefix(""));
        ui.label(":");
        ui.add(egui::DragValue::new(&mut minute).range(0..=59));
        ui.label(":");
        ui.add(egui::DragValue::new(&mut second).range(0..=59));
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
            return;
        }
        state.parts.time = NaiveTime::from_hms_opt(hour, minute, second).or(state.parts.time);
    });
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
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or_else(|| Local::now().date_naive());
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
    fn parse_preserves_fractional_seconds_and_offset() {
        let parts = parse_temporal("2025-04-22 02:50:27.724123+00", "timestamptz");
        assert_eq!(parts.frac_digits, 6);
        assert_eq!(parts.tz, "+00");
        assert!(parts.has_date && parts.has_time);
        let formatted = format_temporal(&parts);
        assert!(formatted.starts_with("2025-04-22 02:50:27.724123"), "{formatted}");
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
