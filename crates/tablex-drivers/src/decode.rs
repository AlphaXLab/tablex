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
