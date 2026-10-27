//! ER diagram for the tables in one schema: columns, primary keys, and foreign keys.

use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use tablex_core::{CellValue, EngineKind, ResultSet};
use uuid::Uuid;

use crate::theme;

use super::TableXApp;

const MAX_TABLES: usize = 40;
const HEADER_H: f32 = 28.0;
const ROW_H: f32 = 18.0;
const BOX_PAD: f32 = 10.0;
const MIN_W: f32 = 176.0;
const GAP_X: f32 = 72.0;
const GAP_Y: f32 = 40.0;

#[derive(Clone, Debug)]
pub(super) struct Model {
    pub tables: Vec<TableBox>,
    pub edges: Vec<Edge>,
    pub width: f32,
    pub height: f32,
    pub truncated: bool,
}

#[derive(Clone, Debug)]
pub(super) struct TableBox {
    pub name: String,
    pub columns: Vec<Column>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug)]
pub(super) struct Column {
    pub name: String,
    pub type_name: String,
    pub pk: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Edge {
    pub from_table: usize,
    pub from_col: usize,
    pub to_table: usize,
    pub to_col: usize,
}

pub(super) struct Session {
    pub connection_id: Uuid,
    pub schema: String,
    pub engine: EngineKind,
    pub model: Option<Model>,
    pub loading: bool,
    pub error: Option<String>,
    pub pan: Vec2,
    pub zoom: f32,
}

impl Session {
    pub(super) fn new(connection_id: Uuid, schema: String, engine: EngineKind) -> Self {
        Self {
            connection_id,
            schema,
            engine,
            model: None,
            loading: true,
            error: None,
            pan: Vec2::new(16.0, 16.0),
            zoom: 1.0,
        }
    }
}

pub(super) fn column_sql(engine: EngineKind, schema: &str) -> Option<String> {
    let schema = lit(if schema.is_empty() { "public" } else { schema });
    match engine {
        EngineKind::Postgres => Some(format!(
            "SELECT c.table_name, c.column_name, c.data_type, \
                CASE WHEN EXISTS ( \
                    SELECT 1 FROM information_schema.table_constraints tc \
                    JOIN information_schema.key_column_usage kcu \
                      ON tc.constraint_name = kcu.constraint_name \
                     AND tc.table_schema = kcu.table_schema \
                     AND tc.table_name = kcu.table_name \
                    WHERE tc.constraint_type = 'PRIMARY KEY' \
                      AND tc.table_schema = c.table_schema \
                      AND tc.table_name = c.table_name \
                      AND kcu.column_name = c.column_name \
                ) THEN 'PK' ELSE '' END AS column_key \
             FROM information_schema.columns c \
             JOIN information_schema.tables t \
               ON t.table_schema = c.table_schema AND t.table_name = c.table_name \
             WHERE c.table_schema = {schema} AND t.table_type = 'BASE TABLE' \
             ORDER BY c.table_name, c.ordinal_position"
        )),
        EngineKind::Mysql => Some(format!(
            "SELECT table_name, column_name, data_type, column_key \
             FROM information_schema.columns \
             WHERE table_schema = {schema} \
             ORDER BY table_name, ordinal_position"
        )),
        EngineKind::Sqlite => Some(
            "SELECT m.name AS table_name, p.name AS column_name, p.type AS data_type, \
                CASE WHEN p.pk > 0 THEN 'PK' ELSE '' END AS column_key \
             FROM sqlite_master m \
             JOIN pragma_table_info(m.name) p \
             WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%' \
             ORDER BY m.name, p.cid"
                .into(),
        ),
        EngineKind::SqlServer | EngineKind::Redis => None,
    }
}

pub(super) fn column_sql_for(engine: EngineKind, schema: &str) -> Option<String> {
    match engine {
        EngineKind::SqlServer => {
            let schema = lit(if schema.is_empty() { "dbo" } else { schema });
            Some(format!(
                "SELECT c.TABLE_NAME AS table_name, c.COLUMN_NAME AS column_name, \
                    c.DATA_TYPE AS data_type, \
                    CASE WHEN EXISTS ( \
                        SELECT 1 FROM INFORMATION_SCHEMA.KEY_COLUMN_USAGE k \
                        JOIN INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc \
                          ON tc.CONSTRAINT_NAME = k.CONSTRAINT_NAME \
                         AND tc.TABLE_SCHEMA = k.TABLE_SCHEMA \
                        WHERE tc.CONSTRAINT_TYPE = 'PRIMARY KEY' \
                          AND k.TABLE_SCHEMA = c.TABLE_SCHEMA \
                          AND k.TABLE_NAME = c.TABLE_NAME \
                          AND k.COLUMN_NAME = c.COLUMN_NAME \
                    ) THEN 'PK' ELSE '' END AS column_key \
                 FROM INFORMATION_SCHEMA.COLUMNS c \
                 JOIN INFORMATION_SCHEMA.TABLES t \
                   ON t.TABLE_SCHEMA = c.TABLE_SCHEMA AND t.TABLE_NAME = c.TABLE_NAME \
                 WHERE c.TABLE_SCHEMA = {schema} AND t.TABLE_TYPE = 'BASE TABLE' \
                 ORDER BY c.TABLE_NAME, c.ORDINAL_POSITION"
            ))
        }
        _ => column_sql(engine, schema),
    }
}

pub(super) fn fk_sql(engine: EngineKind, schema: &str) -> Option<String> {
    match engine {
        EngineKind::Postgres => {
            let schema = lit(if schema.is_empty() { "public" } else { schema });
            Some(format!(
                "SELECT tc.table_name, kcu.column_name, \
                    ccu.table_name AS foreign_table, ccu.column_name AS foreign_column \
                 FROM information_schema.table_constraints tc \
                 JOIN information_schema.key_column_usage kcu \
                   ON tc.constraint_name = kcu.constraint_name \
                  AND tc.table_schema = kcu.table_schema \
                  AND tc.table_name = kcu.table_name \
                 JOIN information_schema.constraint_column_usage ccu \
                   ON ccu.constraint_name = tc.constraint_name \
                  AND ccu.table_schema = tc.table_schema \
                 WHERE tc.constraint_type = 'FOREIGN KEY' AND tc.table_schema = {schema}"
            ))
        }
        EngineKind::Mysql => {
            let schema = lit(schema);
            Some(format!(
                "SELECT table_name, column_name, \
                    referenced_table_name AS foreign_table, \
                    referenced_column_name AS foreign_column \
                 FROM information_schema.key_column_usage \
                 WHERE table_schema = {schema} AND referenced_table_name IS NOT NULL"
            ))
        }
        EngineKind::Sqlite => Some(
            "SELECT m.name AS table_name, f.\"from\" AS column_name, \
                f.\"table\" AS foreign_table, f.\"to\" AS foreign_column \
             FROM sqlite_master m \
             JOIN pragma_foreign_key_list(m.name) f \
             WHERE m.type = 'table'"
                .into(),
        ),
        EngineKind::SqlServer => {
            let schema = lit(if schema.is_empty() { "dbo" } else { schema });
            Some(format!(
                "SELECT OBJECT_NAME(fk.parent_object_id) AS table_name, \
                    COL_NAME(fkc.parent_object_id, fkc.parent_column_id) AS column_name, \
                    OBJECT_NAME(fk.referenced_object_id) AS foreign_table, \
                    COL_NAME(fkc.referenced_object_id, fkc.referenced_column_id) AS foreign_column \
                 FROM sys.foreign_keys fk \
                 JOIN sys.foreign_key_columns fkc ON fkc.constraint_object_id = fk.object_id \
                 WHERE SCHEMA_NAME(fk.schema_id) = {schema}"
            ))
        }
        EngineKind::Redis => None,
    }
}

pub(super) fn tables_from_result(result: Option<&ResultSet>) -> Model {
    let Some(result) = result else {
        return Model {
            tables: Vec::new(),
            edges: Vec::new(),
            width: 0.0,
            height: 0.0,
            truncated: false,
        };
    };
    let table_at = idx(result, &["table_name", "table"]);
    let column_at = idx(result, &["column_name", "column"]);
    let type_at = idx(result, &["data_type", "type", "column_type"]);
    let key_at = idx(result, &["column_key", "pk"]);
    let mut tables: Vec<TableBox> = Vec::new();
    for row in &result.rows {
        let Some(table) = text(row, table_at) else {
            continue;
        };
        let Some(column) = text(row, column_at) else {
            continue;
        };
        let type_name = text(row, type_at).unwrap_or_default();
        let key = text(row, key_at).unwrap_or_default();
        let pk = {
            let key = key.to_ascii_lowercase();
            key == "pk" || key == "pri" || key == "primary" || key == "1"
        };
        if let Some(existing) = tables.iter_mut().find(|item| item.name == table) {
            existing.columns.push(Column {
                name: column,
                type_name,
                pk,
            });
        } else {
            tables.push(TableBox {
                name: table,
                columns: vec![Column {
                    name: column,
                    type_name,
                    pk,
                }],
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            });
        }
    }
    tables.sort_by(|left, right| left.name.cmp(&right.name));
    let truncated = tables.len() > MAX_TABLES;
    tables.truncate(MAX_TABLES);
    let mut model = Model {
        tables,
        edges: Vec::new(),
        width: 0.0,
        height: 0.0,
        truncated,
    };
    layout(&mut model);
    model
}

pub(super) fn apply_fks(model: &mut Model, result: Option<&ResultSet>) {
    let Some(result) = result else {
        return;
    };
    let table_at = idx(result, &["table_name"]);
    let column_at = idx(result, &["column_name"]);
    let foreign_table_at = idx(result, &["foreign_table", "referenced_table_name"]);
    let foreign_column_at = idx(result, &["foreign_column", "referenced_column_name"]);
    model.edges.clear();
    for row in &result.rows {
        let Some(from_table) = text(row, table_at) else {
            continue;
        };
        let Some(from_column) = text(row, column_at) else {
            continue;
        };
        let Some(to_table) = text(row, foreign_table_at) else {
            continue;
        };
        let Some(to_column) = text(row, foreign_column_at) else {
            continue;
        };
        let Some(from_index) = model
            .tables
            .iter()
            .position(|table| table.name == from_table)
        else {
            continue;
        };
        let Some(to_index) = model.tables.iter().position(|table| table.name == to_table) else {
            continue;
        };
        let Some(from_col) = model.tables[from_index]
            .columns
            .iter()
            .position(|column| column.name == from_column)
        else {
            continue;
        };
        let Some(to_col) = model.tables[to_index]
            .columns
            .iter()
            .position(|column| column.name == to_column)
        else {
            continue;
        };
        let edge = Edge {
            from_table: from_index,
            from_col,
            to_table: to_index,
            to_col,
        };
        if !model.edges.iter().any(|item| {
            item.from_table == edge.from_table
                && item.from_col == edge.from_col
                && item.to_table == edge.to_table
                && item.to_col == edge.to_col
        }) {
            model.edges.push(edge);
        }
    }
}

pub(super) fn layout(model: &mut Model) {
    let count = model.tables.len().max(1);
    let cols = (count as f32).sqrt().ceil().max(1.0) as usize;
    for table in &mut model.tables {
        let longest = table
            .columns
            .iter()
            .map(|column| column.name.len() + column.type_name.len() + 3)
            .chain(std::iter::once(table.name.len()))
            .max()
            .unwrap_or(8);
        table.w = (longest as f32 * 7.0 + BOX_PAD * 2.0).clamp(MIN_W, 320.0);
        table.h = HEADER_H + ROW_H * table.columns.len().max(1) as f32 + 8.0;
    }
    let mut x = 0.0;
    let mut y = 0.0;
    let mut row_h = 0.0;
    let mut max_x: f32 = 0.0;
    for (index, table) in model.tables.iter_mut().enumerate() {
        if index > 0 && index % cols == 0 {
            y += row_h + GAP_Y;
            x = 0.0;
            row_h = 0.0;
        }
        table.x = x;
        table.y = y;
        row_h = row_h.max(table.h);
        x += table.w + GAP_X;
        max_x = max_x.max(table.x + table.w);
    }
    model.width = max_x + 24.0;
    model.height = y + row_h + 24.0;
}

/// Where a relationship meets each table: the referencing column (crow's foot)
/// and the referenced column, on the sides of the boxes that face each other.
struct RelationLines {
    shaft: [(f32, f32); 2],
    toes: [[(f32, f32); 2]; 3],
    one: [(f32, f32); 2],
}

fn column_anchor_y(table: &TableBox, col: usize) -> f32 {
    table.y + HEADER_H + ROW_H * col as f32 + ROW_H * 0.5
}

fn relation_lines(from: &TableBox, from_col: usize, to: &TableBox, to_col: usize) -> RelationLines {
    let many = column_anchor_y(from, from_col);
    let one_y = column_anchor_y(to, to_col);
    let from_cx = from.x + from.w * 0.5;
    let to_cx = to.x + to.w * 0.5;
    // Facing edges so the segment stays in the gap instead of crossing both boxes.
    let (many_x, one_x) = if from_cx >= to_cx {
        (from.x, to.x + to.w)
    } else {
        (from.x + from.w, to.x)
    };
    let many_pt = (many_x, many);
    let one_pt = (one_x, one_y);
    let dx = one_pt.0 - many_pt.0;
    let dy = one_pt.1 - many_pt.1;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;
    let reach = 10.0;
    let spread = 6.0;
    let meet = (many_pt.0 + ux * reach, many_pt.1 + uy * reach);
    // Sit the "one" bar just outside the referenced box so the fill does not cover it.
    let one_out = (one_pt.0 - ux * 1.5, one_pt.1 - uy * 1.5);
    let bar = 7.0;
    RelationLines {
        shaft: [meet, one_out],
        toes: [
            [meet, many_pt],
            [meet, (many_pt.0 + nx * spread, many_pt.1 + ny * spread)],
            [meet, (many_pt.0 - nx * spread, many_pt.1 - ny * spread)],
        ],
        one: [
            (one_out.0 + nx * bar, one_out.1 + ny * bar),
            (one_out.0 - nx * bar, one_out.1 - ny * bar),
        ],
    }
}

pub(super) fn render_png(model: &Model) -> Vec<u8> {
    let scale = 2u32;
    let width = ((model.width.max(32.0)) as u32 * scale).clamp(32, 4096);
    let height = ((model.height.max(32.0)) as u32 * scale).clamp(32, 4096);
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 3];
    fill(&mut pixels, width, 0x1e, 0x1e, 0x1e);
    for table in &model.tables {
        let x = (table.x * scale as f32) as i32;
        let y = (table.y * scale as f32) as i32;
        let w = (table.w * scale as f32) as i32;
        let h = (table.h * scale as f32) as i32;
        rect(&mut pixels, width, height, x, y, w, h, [0x2a, 0x2d, 0x34]);
        rect(
            &mut pixels,
            width,
            height,
            x,
            y,
            w,
            (HEADER_H * scale as f32) as i32,
            [0x25, 0x28, 0x30],
        );
        stroke_rect(&mut pixels, width, height, x, y, w, h, [0x4c, 0x8d, 0xff]);
        draw_text(
            &mut pixels,
            width,
            height,
            x + 8,
            y + 8,
            &table.name,
            [0xde, 0xde, 0xde],
            scale,
        );
        for (index, column) in table.columns.iter().enumerate() {
            let cy =
                y + (HEADER_H as i32) * scale as i32 + index as i32 * (ROW_H as i32) * scale as i32;
            let color = if column.pk {
                [0xf0, 0xc1, 0x4d]
            } else {
                [0xde, 0xde, 0xde]
            };
            let mark = if column.pk { "PK " } else { "   " };
            let type_name: String = column.type_name.chars().take(16).collect();
            draw_text(
                &mut pixels,
                width,
                height,
                x + 8,
                cy,
                &format!("{mark}{}  {type_name}", column.name),
                color,
                scale,
            );
        }
    }
    for edge in &model.edges {
        if let (Some(from), Some(to)) = (
            model.tables.get(edge.from_table),
            model.tables.get(edge.to_table),
        ) {
            paint_relation_png(
                &mut pixels,
                width,
                height,
                &relation_lines(from, edge.from_col, to, edge.to_col),
                scale as f32,
                [0x6a, 0xa0, 0xff],
            );
        }
    }
    encode_png(width, height, &pixels)
}

fn paint_relation_png(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    lines: &RelationLines,
    scale: f32,
    color: [u8; 3],
) {
    let draw = |pixels: &mut [u8], a: (f32, f32), b: (f32, f32)| {
        line(
            pixels,
            width,
            height,
            a.0 * scale,
            a.1 * scale,
            b.0 * scale,
            b.1 * scale,
            color,
        );
    };
    draw(pixels, lines.shaft[0], lines.shaft[1]);
    for toe in lines.toes {
        draw(pixels, toe[0], toe[1]);
    }
    draw(pixels, lines.one[0], lines.one[1]);
}

fn lit(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn idx(result: &ResultSet, names: &[&str]) -> Option<usize> {
    result.columns.iter().position(|column| {
        let lowered = column.name.to_ascii_lowercase();
        names.iter().any(|name| lowered == *name)
    })
}

fn text(row: &[CellValue], index: Option<usize>) -> Option<String> {
    let index = index?;
    match row.get(index)? {
        CellValue::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

fn fill(pixels: &mut [u8], width: u32, r: u8, g: u8, b: u8) {
    for chunk in pixels.chunks_exact_mut(3) {
        chunk[0] = r;
        chunk[1] = g;
        chunk[2] = b;
    }
    let _ = width;
}

fn put(pixels: &mut [u8], width: u32, height: u32, x: i32, y: i32, color: [u8; 3]) {
    if x < 0 || y < 0 || x as u32 >= width || y as u32 >= height {
        return;
    }
    let index = ((y as u32) * width + x as u32) as usize * 3;
    pixels[index..index + 3].copy_from_slice(&color);
}

fn rect(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: [u8; 3],
) {
    for yy in y..(y + h).max(y) {
        for xx in x..(x + w).max(x) {
            put(pixels, width, height, xx, yy, color);
        }
    }
}

fn stroke_rect(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    color: [u8; 3],
) {
    for xx in x..(x + w) {
        put(pixels, width, height, xx, y, color);
        put(pixels, width, height, xx, y + h - 1, color);
    }
    for yy in y..(y + h) {
        put(pixels, width, height, x, yy, color);
        put(pixels, width, height, x + w - 1, yy, color);
    }
}

fn line(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    color: [u8; 3],
) {
    let mut x0 = x0 as i32;
    let mut y0 = y0 as i32;
    let x1 = x1 as i32;
    let y1 = y1 as i32;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        put(pixels, width, height, x0, y0, color);
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

fn draw_text(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    text: &str,
    color: [u8; 3],
    scale: u32,
) {
    let mut cursor = x;
    for ch in text.chars().take(48) {
        let glyph = glyph(ch);
        for (row, bits) in glyph.iter().enumerate() {
            for col in 0..5 {
                if bits & (1 << (4 - col)) != 0 {
                    rect(
                        pixels,
                        width,
                        height,
                        cursor + col * scale as i32,
                        y + row as i32 * scale as i32,
                        scale as i32,
                        scale as i32,
                        color,
                    );
                }
            }
        }
        cursor += 6 * scale as i32;
    }
}

fn glyph(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 0b11111],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        _ => [
            0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111,
        ],
    }
}

fn encode_png(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize * 3 + 1) * height as usize);
    for y in 0..height {
        raw.push(0);
        let start = (y as usize) * (width as usize) * 3;
        let end = start + (width as usize) * 3;
        raw.extend_from_slice(&rgb[start..end]);
    }
    let mut png = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    let mut ihdr = Vec::new();
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &zlib_store(&raw));
    chunk(&mut png, b"IEND", &[]);
    png
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(kind);
    out.extend(data);
    let crc = crc32(&[&kind[..], data].concat());
    out.extend(crc.to_be_bytes());
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut index = 0;
    while index < data.len() || (index == 0 && data.is_empty()) {
        let end = (index + 65535).min(data.len());
        let block = &data[index..end];
        let final_block = end == data.len();
        out.push(if final_block { 1 } else { 0 });
        let len = block.len() as u16;
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend(block);
        index = end;
        if data.is_empty() {
            break;
        }
    }
    out.extend(adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for byte in data {
        a = (a + *byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

impl TableXApp {
    pub(super) fn open_diagram(&mut self) {
        let Some(connection_id) = self.focus_id().filter(|id| self.is_connected(*id)) else {
            self.push_toast("Connect to a database before generating a diagram.");
            return;
        };
        let Some(engine) = self.engine_of(connection_id) else {
            return;
        };
        if !engine.is_sql() {
            self.push_toast("ER diagrams are for SQL databases.");
            return;
        }
        let schema = self
            .sidebar_selected
            .first()
            .map(|item| item.schema.clone())
            .filter(|schema| !schema.is_empty())
            .unwrap_or_else(|| self.resolved_schema(connection_id));
        let Some(sql) = column_sql_for(engine, &schema) else {
            self.push_toast("This engine has no ER diagram yet.");
            return;
        };
        self.diagram = Some(Session::new(connection_id, schema.clone(), engine));
        self.run_side(
            connection_id,
            sql,
            super::SideKind::DiagramColumns { schema },
            20_000,
        );
    }

    pub(super) fn note_diagram_columns(&mut self, schema: &str, result: Option<ResultSet>) {
        let model = tables_from_result(result.as_ref());
        let empty = model.tables.is_empty();
        let connection_id = self.diagram.as_ref().map(|session| session.connection_id);
        let engine = self.diagram.as_ref().map(|session| session.engine);
        if let Some(session) = self.diagram.as_mut() {
            if session.schema != schema {
                return;
            }
            session.model = Some(model);
            if empty {
                session.loading = false;
                session.error = Some(format!("No tables in schema {schema}."));
                return;
            }
        }
        let (Some(connection_id), Some(engine)) = (connection_id, engine) else {
            return;
        };
        if let Some(sql) = fk_sql(engine, schema) {
            self.run_side(
                connection_id,
                sql,
                super::SideKind::DiagramForeignKeys {
                    schema: schema.to_string(),
                },
                20_000,
            );
        } else if let Some(session) = self.diagram.as_mut() {
            session.loading = false;
        }
    }

    pub(super) fn note_diagram_fks(&mut self, schema: &str, result: Option<ResultSet>) {
        let Some(session) = self.diagram.as_mut() else {
            return;
        };
        if session.schema != schema {
            return;
        }
        if let Some(model) = session.model.as_mut() {
            apply_fks(model, result.as_ref());
        }
        session.loading = false;
    }

    pub(super) fn diagram_failed(&mut self, message: &str, columns: bool) {
        let Some(session) = self.diagram.as_mut() else {
            return;
        };
        session.loading = false;
        if columns {
            session.error = Some(message.to_string());
        } else if session.error.is_none() {
            session.error = Some(format!("Foreign keys were not loaded: {message}"));
        }
    }

    pub(super) fn show_diagram(&mut self) {
        if self.diagram.is_none() {
            return;
        }
        let mut open = true;
        let mut export = false;
        let mut fit = false;
        let mut zoom_delta = 0.0_f32;
        let mut drag = Vec2::ZERO;
        let ctx = self.ctx.clone();
        let title = self
            .diagram
            .as_ref()
            .map(|session| format!("ER diagram — {}", session.schema))
            .unwrap_or_else(|| "ER diagram".into());
        egui::Window::new(title)
            .id(egui::Id::unique("er-diagram"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(egui::vec2(920.0, 640.0))
            .min_width(640.0)
            .min_height(420.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .show(&ctx, |ui| {
                let Some(session) = self.diagram.as_mut() else {
                    return;
                };
                ui.horizontal(|ui| {
                    if ui.button("−").clicked() {
                        zoom_delta = -0.1;
                    }
                    ui.label(format!("{:.0}%", session.zoom * 100.0));
                    if ui.button("+").clicked() {
                        zoom_delta = 0.1;
                    }
                    if ui.button("Fit").clicked() {
                        fit = true;
                    }
                    if ui.button("Export PNG…").clicked() {
                        export = true;
                    }
                    if session.loading {
                        ui.spinner();
                        ui.label("Reading columns and foreign keys…");
                    } else if let Some(model) = &session.model {
                        let extra = if model.truncated {
                            " (first 40 tables)"
                        } else {
                            ""
                        };
                        ui.label(format!(
                            "{} tables · {} relationships{extra}",
                            model.tables.len(),
                            model.edges.len()
                        ));
                    }
                });
                if let Some(error) = &session.error {
                    ui.label(rich_text_error(ui, error));
                }
                ui.add_space(6.0);
                let size = egui::vec2(
                    ui.available_width().max(600.0),
                    ui.available_height().max(360.0),
                );
                let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                if response.dragged() {
                    drag = response.drag_delta();
                }
                if response.hovered() {
                    let scroll = ui.input(|input| input.smooth_scroll_delta.y);
                    if scroll.abs() > 0.0 {
                        zoom_delta += scroll * 0.001;
                    }
                }
                let pal = theme::palette(ui.visuals().dark_mode);
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(6), pal.canvas);
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(6),
                    Stroke::new(1.0, pal.separator),
                    egui::StrokeKind::Inside,
                );
                if let Some(model) = &session.model {
                    let zoom = session.zoom;
                    let origin = rect.min + session.pan;
                    let mut painter = ui.painter().clone();
                    painter.set_clip_rect(rect.shrink(1.0));
                    for table in &model.tables {
                        let box_rect = Rect::from_min_size(
                            origin + Vec2::new(table.x * zoom, table.y * zoom),
                            Vec2::new(table.w * zoom, table.h * zoom),
                        );
                        painter.rect_filled(box_rect, CornerRadius::same(6), pal.elevated);
                        let header = Rect::from_min_size(
                            box_rect.min,
                            Vec2::new(box_rect.width(), HEADER_H * zoom),
                        );
                        painter.rect_filled(header, CornerRadius::same(6), pal.sidebar);
                        painter.rect_stroke(
                            box_rect,
                            CornerRadius::same(6),
                            Stroke::new(1.0, pal.accent),
                            egui::StrokeKind::Inside,
                        );
                        painter.text(
                            header.left_center() + Vec2::new(8.0 * zoom, 0.0),
                            Align2::LEFT_CENTER,
                            &table.name,
                            theme::semi((13.0 * zoom).clamp(9.0, 18.0)),
                            pal.text,
                        );
                        for (index, column) in table.columns.iter().enumerate() {
                            let y = box_rect.min.y + (HEADER_H + ROW_H * index as f32 + 4.0) * zoom;
                            let mark = if column.pk { "PK" } else { "" };
                            let color = if column.pk { pal.ok } else { pal.text };
                            painter.text(
                                Pos2::new(box_rect.min.x + 8.0 * zoom, y),
                                Align2::LEFT_TOP,
                                format!("{mark:2}  {}", column.name),
                                theme::mono((11.5 * zoom).clamp(8.0, 16.0)),
                                color,
                            );
                            let type_name: String = column.type_name.chars().take(18).collect();
                            painter.text(
                                Pos2::new(box_rect.max.x - 8.0 * zoom, y),
                                Align2::RIGHT_TOP,
                                type_name,
                                theme::ui((11.0 * zoom).clamp(8.0, 15.0)),
                                pal.text_muted,
                            );
                        }
                    }
                    let stroke = Stroke::new(1.5, pal.accent);
                    for edge in &model.edges {
                        if let (Some(from), Some(to)) = (
                            model.tables.get(edge.from_table),
                            model.tables.get(edge.to_table),
                        ) {
                            let lines = relation_lines(from, edge.from_col, to, edge.to_col);
                            let pt = |p: (f32, f32)| origin + Vec2::new(p.0 * zoom, p.1 * zoom);
                            painter.line_segment([pt(lines.shaft[0]), pt(lines.shaft[1])], stroke);
                            for toe in lines.toes {
                                painter.line_segment([pt(toe[0]), pt(toe[1])], stroke);
                            }
                            painter.line_segment([pt(lines.one[0]), pt(lines.one[1])], stroke);
                        }
                    }
                }
            });
        if let Some(session) = self.diagram.as_mut() {
            session.pan += drag;
            if (zoom_delta).abs() > 0.0 {
                session.zoom = (session.zoom + zoom_delta).clamp(0.35, 2.5);
            }
            if fit {
                session.pan = Vec2::new(16.0, 16.0);
                session.zoom = 1.0;
            }
        }
        if export {
            self.export_diagram_png();
        }
        if !open {
            self.diagram = None;
        }
    }

    pub(super) fn export_diagram_png(&mut self) {
        let Some(model) = self
            .diagram
            .as_ref()
            .and_then(|session| session.model.clone())
        else {
            self.push_toast("The diagram is still loading.");
            return;
        };
        if model.tables.is_empty() {
            self.push_toast("There is nothing to export.");
            return;
        }
        if let Some(path) = std::env::var_os("TABLEX_E2E_PNG") {
            self.write_diagram_png(std::path::PathBuf::from(path));
            return;
        }
        self.prompt_for(super::path_prompt::PathPurpose::Diagram);
    }

    pub(super) fn write_diagram_png(&mut self, path: std::path::PathBuf) {
        let Some(model) = self
            .diagram
            .as_ref()
            .and_then(|session| session.model.clone())
        else {
            self.push_toast("The diagram is still loading.");
            return;
        };
        let bytes = render_png(&model);
        let path = if path.extension().is_some() {
            path
        } else {
            path.with_extension("png")
        };
        match std::fs::write(&path, bytes) {
            Ok(()) => self.push_toast(format!(
                "Exported {} tables to {}",
                model.tables.len(),
                path.display()
            )),
            Err(err) => self.push_toast(format!("Export failed: {err}")),
        }
    }
}

fn rich_text_error(ui: &egui::Ui, text: &str) -> egui::RichText {
    let pal = theme::palette(ui.visuals().dark_mode);
    egui::RichText::new(text).color(pal.danger).size(12.5)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tablex_core::ColumnInfo;

    fn set(columns: &[&str], rows: Vec<Vec<&str>>) -> ResultSet {
        ResultSet {
            columns: columns
                .iter()
                .map(|name| ColumnInfo {
                    name: (*name).into(),
                    type_name: "text".into(),
                })
                .collect(),
            rows: rows
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .map(|cell| CellValue::Text(cell.into()))
                        .collect()
                })
                .collect(),
            truncated: false,
        }
    }

    #[test]
    fn layout_places_tables_and_links_foreign_keys() {
        let columns = set(
            &["table_name", "column_name", "data_type", "column_key"],
            vec![
                vec!["customers", "id", "int", "PK"],
                vec!["customers", "name", "text", ""],
                vec!["orders", "id", "int", "PK"],
                vec!["orders", "customer_id", "int", ""],
            ],
        );
        let mut model = tables_from_result(Some(&columns));
        assert_eq!(model.tables.len(), 2);
        let fks = set(
            &[
                "table_name",
                "column_name",
                "foreign_table",
                "foreign_column",
            ],
            vec![vec!["orders", "customer_id", "customers", "id"]],
        );
        apply_fks(&mut model, Some(&fks));
        assert_eq!(model.edges.len(), 1);
        let edge = &model.edges[0];
        let orders = &model.tables[edge.from_table];
        let customers = &model.tables[edge.to_table];
        assert_eq!(orders.name, "orders");
        assert_eq!(customers.name, "customers");
        assert_eq!(orders.columns[edge.from_col].name, "customer_id");
        assert_eq!(customers.columns[edge.to_col].name, "id");
        let lines = relation_lines(orders, edge.from_col, customers, edge.to_col);
        assert!(
            (lines.toes[0][1].0 - orders.x).abs() < 0.01,
            "crow's foot anchors on the side of orders that faces customers"
        );
        let fk_y = column_anchor_y(orders, edge.from_col);
        let id_y = column_anchor_y(customers, 0);
        assert!((lines.toes[0][1].1 - fk_y).abs() < 0.01);
        let bar_y = (lines.one[0].1 + lines.one[1].1) * 0.5;
        assert!(
            (bar_y - id_y).abs() < 2.0,
            "referenced end should sit on customers.id, bar_y={bar_y} id_y={id_y}"
        );
        assert!(
            (lines.shaft[1].0 - (customers.x + customers.w)).abs() < 2.0,
            "referenced end should meet the side of customers that faces orders"
        );
        assert!(fk_y > id_y);
        assert!(model.width > model.tables[0].w);
        let png = render_png(&model);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.len() > 200);
        let sql = column_sql(EngineKind::Sqlite, "main").unwrap();
        assert!(sql.contains("pragma_table_info"));
        let quoted = column_sql(EngineKind::Postgres, "app';x").unwrap();
        assert!(quoted.contains("'app'';x'"), "{quoted}");
    }
}
