use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use sqlx::{Column, ColumnIndex, Row, TypeInfo, ValueRef};

use tablex_core::{CellValue, ColumnInfo};

pub fn is_null<R: Row>(row: &R, index: usize) -> bool
where
    usize: ColumnIndex<R>,
{
    match row.try_get_raw(index) {
        Ok(value) => value.is_null(),
        Err(_) => false,
    }
}

pub fn columns_of<R: Row>(row: &R) -> Vec<ColumnInfo> {
    row.columns()
        .iter()
        .map(|column| ColumnInfo {
            name: column.name().to_string(),
            type_name: column.type_info().name().to_string(),
        })
        .collect()
}

pub fn try_text<'a, R, T>(row: &'a R, index: usize) -> Option<CellValue>
where
    R: Row,
    usize: ColumnIndex<R>,
    T: sqlx::Decode<'a, R::Database> + sqlx::Type<R::Database> + ToString,
{
    row.try_get::<T, _>(index)
        .ok()
        .map(|value| CellValue::Text(value.to_string()))
}

/// `DateTime<Utc>`'s Display appends `" UTC"`; TablePlus shows the bare value.
pub fn try_timestamptz_utc<'a, R>(row: &'a R, index: usize) -> Option<CellValue>
where
    R: Row,
    usize: ColumnIndex<R>,
    DateTime<Utc>: sqlx::Decode<'a, R::Database> + sqlx::Type<R::Database>,
{
    row.try_get::<DateTime<Utc>, _>(index)
        .ok()
        .map(|value| CellValue::Text(format_utc_timestamp(value)))
}

/// Keep the offset when the driver type includes one; never append a bare `" UTC"`.
pub fn try_timestamptz_offset<'a, R>(row: &'a R, index: usize) -> Option<CellValue>
where
    R: Row,
    usize: ColumnIndex<R>,
    DateTime<FixedOffset>: sqlx::Decode<'a, R::Database> + sqlx::Type<R::Database>,
{
    row.try_get::<DateTime<FixedOffset>, _>(index)
        .ok()
        .map(|value| CellValue::Text(format_offset_timestamp(value)))
}

pub fn try_naive_date<'a, R>(row: &'a R, index: usize) -> Option<CellValue>
where
    R: Row,
    usize: ColumnIndex<R>,
    NaiveDate: sqlx::Decode<'a, R::Database> + sqlx::Type<R::Database>,
{
    try_text::<R, NaiveDate>(row, index)
}

pub fn try_naive_time<'a, R>(row: &'a R, index: usize) -> Option<CellValue>
where
    R: Row,
    usize: ColumnIndex<R>,
    NaiveTime: sqlx::Decode<'a, R::Database> + sqlx::Type<R::Database>,
{
    try_text::<R, NaiveTime>(row, index)
}

pub fn try_naive_datetime<'a, R>(row: &'a R, index: usize) -> Option<CellValue>
where
    R: Row,
    usize: ColumnIndex<R>,
    NaiveDateTime: sqlx::Decode<'a, R::Database> + sqlx::Type<R::Database>,
{
    try_text::<R, NaiveDateTime>(row, index)
}

fn format_utc_timestamp(value: DateTime<Utc>) -> String {
    // Match driver precision without the trailing " UTC" chrono Display adds.
    let raw = value.format("%Y-%m-%d %H:%M:%S%.6f").to_string();
    trim_fraction_zeros(&raw)
}

fn format_offset_timestamp(value: DateTime<FixedOffset>) -> String {
    let raw = value.format("%Y-%m-%d %H:%M:%S%.6f %:z").to_string();
    // Trim fractional zeros before the offset: "…27.724000 +00:00" → "…27.724 +00:00"
    if let Some((body, offset)) = raw.rsplit_once(' ') {
        format!("{} {}", trim_fraction_zeros(body), offset)
    } else {
        raw
    }
}

fn trim_fraction_zeros(text: &str) -> String {
    if !text.contains('.') {
        return text.to_string();
    }
    let trimmed = text.trim_end_matches('0');
    trimmed.trim_end_matches('.').to_string()
}

pub fn try_bytes<'a, R>(row: &'a R, index: usize) -> Option<CellValue>
where
    R: Row,
    usize: ColumnIndex<R>,
    Vec<u8>: sqlx::Decode<'a, R::Database> + sqlx::Type<R::Database>,
{
    row.try_get::<Vec<u8>, _>(index)
        .ok()
        .map(|bytes| CellValue::Text(format_bytes(&bytes)))
}

pub fn format_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let shown = if bytes.len() > 64 {
        &bytes[..64]
    } else {
        bytes
    };
    let mut text = String::from("\\x");
    for byte in shown {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 0x0f) as usize] as char);
    }
    if bytes.len() > 64 {
        text.push_str(&format!("… ({} bytes)", bytes.len()));
    }
    text
}

pub fn fallback(type_name: &str) -> CellValue {
    CellValue::Text(format!("<{type_name}>"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone, Timelike, Utc};

    #[test]
    fn utc_timestamp_omits_trailing_utc_label() {
        let value = Utc
            .with_ymd_and_hms(2024, 6, 15, 12, 30, 45)
            .unwrap()
            .with_nanosecond(724_000_000)
            .unwrap();
        let text = format_utc_timestamp(value);
        assert_eq!(text, "2024-06-15 12:30:45.724");
        assert!(!text.contains("UTC"));
    }

    #[test]
    fn offset_timestamp_keeps_zone_offset() {
        let offset = FixedOffset::east_opt(8 * 3600).unwrap();
        let value = offset
            .with_ymd_and_hms(2024, 6, 15, 20, 30, 45)
            .unwrap()
            .with_nanosecond(724_000_000)
            .unwrap();
        let text = format_offset_timestamp(value);
        assert!(text.starts_with("2024-06-15 20:30:45.724"));
        assert!(text.ends_with("+08:00"));
        assert!(!text.contains("UTC"));
    }
}
