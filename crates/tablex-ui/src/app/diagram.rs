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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum LayoutKind {
    #[default]
    Compact,
    LeftRight,
    Pipeline,
    Snowflake,
}

impl LayoutKind {
    const ALL: [Self; 4] = [
        Self::LeftRight,
        Self::Pipeline,
        Self::Snowflake,
        Self::Compact,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::LeftRight => "Left-right",
            Self::Pipeline => "Pipeline",
            Self::Snowflake => "Snowflake",
            Self::Compact => "Compact",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::LeftRight => "Arrange tables left to right following their foreign-key relationships. Best for schemas with long relationship chains.",
            Self::Pipeline => "Arrange tables left to right along their data-dependency lineage. Table groups become stages ordered left to right, with their tables stacked vertically.",
            Self::Snowflake => "Arrange tables in a snowflake shape, with the most connected tables in the center. Ideal for densely connected diagrams like data warehouses.",
            Self::Compact => "Arrange tables in a compact rectangle layout. Ideal for diagrams with few relationships and tables.",
        }
    }

    fn shortcut(self) -> &'static str {
        match self {
            Self::LeftRight => "1",
            Self::Pipeline => "2",
            Self::Snowflake => "3",
            Self::Compact => "4",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum DetailMode {
    #[default]
    Full,
    ColumnsOnly,
    KeysOnly,
    TablesOnly,
}

impl DetailMode {
    const ALL: [Self; 4] = [
        Self::Full,
        Self::ColumnsOnly,
        Self::KeysOnly,
        Self::TablesOnly,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Full => "Full (PK + Types)",
            Self::ColumnsOnly => "Columns only",
            Self::KeysOnly => "Keys only",
            Self::TablesOnly => "Tables only",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Model {
    pub tables: Vec<TableBox>,
    pub edges: Vec<Edge>,
    pub width: f32,
    pub height: f32,
    pub truncated: bool,
    pub detail: DetailMode,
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
    pub target_zoom: f32,
    pub zoom_anchor: Vec2,
    pub layout: LayoutKind,
    pub highlight_relationships: bool,
    pub show_grid: bool,
    pub pan_mode: bool,
    pub show_minimap: bool,
    pub show_tables_panel: bool,
    pub table_search: String,
    pub hidden_tables: std::collections::HashSet<String>,
    pub dragging_table: Option<usize>,
    pub last_canvas_size: Vec2,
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
            target_zoom: 1.0,
            zoom_anchor: Vec2::new(440.0, 280.0),
            layout: LayoutKind::Compact,
            highlight_relationships: false,
            show_grid: true,
            pan_mode: false,
            show_minimap: true,
            show_tables_panel: true,
            table_search: String::new(),
            hidden_tables: std::collections::HashSet::new(),
            dragging_table: None,
            last_canvas_size: Vec2::new(880.0, 560.0),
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
            detail: DetailMode::Full,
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
        detail: DetailMode::Full,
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

fn is_key_column(model: &Model, table_idx: usize, col_idx: usize) -> bool {
    let Some(table) = model.tables.get(table_idx) else {
        return false;
    };
    if table.columns.get(col_idx).is_some_and(|c| c.pk) {
        return true;
    }
    model.edges.iter().any(|edge| {
        (edge.from_table == table_idx && edge.from_col == col_idx)
            || (edge.to_table == table_idx && edge.to_col == col_idx)
    })
}

fn visible_columns<'a>(model: &'a Model, table_idx: usize) -> Vec<(usize, &'a Column)> {
    let Some(table) = model.tables.get(table_idx) else {
        return Vec::new();
    };
    match model.detail {
        DetailMode::Full | DetailMode::ColumnsOnly => table.columns.iter().enumerate().collect(),
        DetailMode::KeysOnly => {
            let keys: Vec<(usize, &Column)> = table
                .columns
                .iter()
                .enumerate()
                .filter(|(idx, _)| is_key_column(model, table_idx, *idx))
                .collect();
            if keys.is_empty() {
                table.columns.iter().enumerate().take(1).collect()
            } else {
                keys
            }
        }
        DetailMode::TablesOnly => Vec::new(),
    }
}

pub(super) fn update_table_sizes(model: &mut Model) {
    let detail = model.detail;
    let widths_heights: Vec<(f32, f32)> = (0..model.tables.len())
        .map(|table_idx| {
            let table = &model.tables[table_idx];
            match detail {
                DetailMode::TablesOnly => {
                    let w = (table.name.len() as f32 * 7.5 + BOX_PAD * 2.0).clamp(MIN_W, 320.0);
                    (w, HEADER_H + 6.0)
                }
                DetailMode::ColumnsOnly => {
                    let vis = visible_columns(model, table_idx);
                    let longest = vis
                        .iter()
                        .map(|(_, column)| column.name.len() + 3)
                        .chain(std::iter::once(table.name.len()))
                        .max()
                        .unwrap_or(8);
                    let w = (longest as f32 * 7.0 + BOX_PAD * 2.0).clamp(MIN_W, 320.0);
                    let h = HEADER_H + ROW_H * vis.len().max(1) as f32 + 8.0;
                    (w, h)
                }
                DetailMode::KeysOnly | DetailMode::Full => {
                    let vis = visible_columns(model, table_idx);
                    let longest = vis
                        .iter()
                        .map(|(_, column)| column.name.len() + column.type_name.len() + 3)
                        .chain(std::iter::once(table.name.len()))
                        .max()
                        .unwrap_or(8);
                    let w = (longest as f32 * 7.0 + BOX_PAD * 2.0).clamp(MIN_W, 320.0);
                    let h = HEADER_H + ROW_H * vis.len().max(1) as f32 + 8.0;
                    (w, h)
                }
            }
        })
        .collect();
    for (table, (w, h)) in model.tables.iter_mut().zip(widths_heights) {
        table.w = w;
        table.h = h;
    }
}

pub(super) fn recompute_bounds(model: &mut Model) {
    if model.tables.is_empty() {
        model.width = 0.0;
        model.height = 0.0;
        return;
    }
    let min_x = model
        .tables
        .iter()
        .map(|t| t.x)
        .fold(f32::INFINITY, f32::min)
        .min(0.0);
    let min_y = model
        .tables
        .iter()
        .map(|t| t.y)
        .fold(f32::INFINITY, f32::min)
        .min(0.0);
    let max_x = model
        .tables
        .iter()
        .map(|t| t.x + t.w)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = model
        .tables
        .iter()
        .map(|t| t.y + t.h)
        .fold(f32::NEG_INFINITY, f32::max);
    model.width = (max_x - min_x) + 24.0;
    model.height = (max_y - min_y) + 24.0;
}

pub(super) fn layout(model: &mut Model) {
    apply_layout(model, LayoutKind::Compact);
}

pub(super) fn apply_layout(model: &mut Model, kind: LayoutKind) {
    update_table_sizes(model);
    if model.tables.is_empty() {
        model.width = 0.0;
        model.height = 0.0;
        return;
    }
    match kind {
        LayoutKind::Compact => layout_grid(model),
        LayoutKind::LeftRight => layout_left_right(model),
        LayoutKind::Pipeline => layout_pipeline(model),
        LayoutKind::Snowflake => layout_snowflake(model),
    }
    recompute_bounds(model);
}

fn layout_grid(model: &mut Model) {
    let count = model.tables.len();
    if count == 0 {
        return;
    }
    let cols = (count as f32).sqrt().ceil().max(1.0) as usize;
    // Pack into balanced masonry columns so tall tables don't leave huge gaps in short rows.
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|&a, &b| {
        model.tables[b]
            .h
            .partial_cmp(&model.tables[a].h)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| model.tables[a].name.cmp(&model.tables[b].name))
    });
    let mut col_lists: Vec<Vec<usize>> = vec![Vec::new(); cols];
    let mut col_heights: Vec<f32> = vec![0.0; cols];
    let mut col_widths: Vec<f32> = vec![0.0; cols];
    for idx in order {
        let best = col_heights
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
            .unwrap_or(0);
        col_lists[best].push(idx);
        col_heights[best] += model.tables[idx].h + GAP_Y;
        col_widths[best] = col_widths[best].max(model.tables[idx].w);
    }
    let mut x = 0.0;
    for c in 0..cols {
        let mut y = 0.0;
        for &idx in &col_lists[c] {
            model.tables[idx].x = x;
            model.tables[idx].y = y;
            y += model.tables[idx].h + GAP_Y;
        }
        x += col_widths[c] + GAP_X;
    }
}

fn layout_left_right(model: &mut Model) {
    let n = model.tables.len();
    if n == 0 {
        return;
    }
    let mut parents: Vec<Vec<usize>> = vec![Vec::new(); n];
    for edge in &model.edges {
        if edge.from_table != edge.to_table && edge.from_table < n && edge.to_table < n {
            parents[edge.from_table].push(edge.to_table);
        }
    }
    let mut levels = vec![0usize; n];
    for _ in 0..n {
        let mut changed = false;
        for edge in &model.edges {
            if edge.from_table != edge.to_table && edge.from_table < n && edge.to_table < n {
                let next = (levels[edge.to_table] + 1).min(n - 1);
                if next > levels[edge.from_table] {
                    levels[edge.from_table] = next;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let max_level = levels.iter().copied().max().unwrap_or(0);
    let mut cols: Vec<Vec<usize>> = Vec::new();
    for lvl in 0..=max_level {
        let group: Vec<usize> = (0..n).filter(|&i| levels[i] == lvl).collect();
        if !group.is_empty() {
            cols.push(group);
        }
    }
    // Order each column by parent Y barycenter to minimize crossings.
    let mut placed_y: Vec<Option<f32>> = vec![None; n];
    let mut col_heights = Vec::with_capacity(cols.len());
    for col in &mut cols {
        col.sort_by(|&a, &b| {
            let avg = |t: usize| -> f32 {
                let ys: Vec<f32> = parents[t].iter().filter_map(|&p| placed_y[p]).collect();
                if ys.is_empty() {
                    f32::INFINITY
                } else {
                    ys.iter().sum::<f32>() / ys.len() as f32
                }
            };
            avg(a)
                .partial_cmp(&avg(b))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| model.tables[a].name.cmp(&model.tables[b].name))
        });
        let h: f32 = col.iter().map(|&i| model.tables[i].h).sum::<f32>()
            + GAP_Y * col.len().saturating_sub(1) as f32;
        col_heights.push(h);
        let mut y = 0.0;
        for &idx in col.iter() {
            placed_y[idx] = Some(y + model.tables[idx].h * 0.5);
            y += model.tables[idx].h + GAP_Y;
        }
    }
    let max_h = col_heights.iter().copied().fold(0.0_f32, f32::max);
    let mut x = 0.0;
    for (col_idx, col) in cols.iter().enumerate() {
        let mut y = ((max_h - col_heights[col_idx]) * 0.5).max(0.0);
        let mut col_w: f32 = 0.0;
        for &idx in col {
            model.tables[idx].x = x;
            model.tables[idx].y = y;
            y += model.tables[idx].h + GAP_Y;
            col_w = col_w.max(model.tables[idx].w);
        }
        x += col_w + GAP_X + 48.0;
    }
}

fn layout_pipeline(model: &mut Model) {
    let n = model.tables.len();
    if n == 0 {
        return;
    }
    let mut degree = vec![0usize; n];
    let mut parents: Vec<Vec<usize>> = vec![Vec::new(); n];
    for edge in &model.edges {
        if edge.from_table < n && edge.to_table < n && edge.from_table != edge.to_table {
            degree[edge.from_table] += 1;
            degree[edge.to_table] += 1;
            parents[edge.from_table].push(edge.to_table);
        }
    }
    let mut stages = vec![0usize; n];
    for _ in 0..n {
        let mut changed = false;
        for edge in &model.edges {
            if edge.from_table != edge.to_table && edge.from_table < n && edge.to_table < n {
                let next = (stages[edge.to_table] + 1).min(n - 1);
                if next > stages[edge.from_table] {
                    stages[edge.from_table] = next;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let max_stage = stages
        .iter()
        .enumerate()
        .filter(|(i, _)| degree[*i] > 0)
        .map(|(_, &s)| s)
        .max()
        .unwrap_or(0);
    let mut placed_y: Vec<Option<f32>> = vec![None; n];
    let mut cols: Vec<Vec<usize>> = Vec::new();
    for s in 0..=max_stage {
        let mut group: Vec<usize> = (0..n)
            .filter(|&i| degree[i] > 0 && stages[i] == s)
            .collect();
        if group.is_empty() {
            continue;
        }
        group.sort_by(|&a, &b| {
            let avg = |t: usize| -> f32 {
                let ys: Vec<f32> = parents[t].iter().filter_map(|&p| placed_y[p]).collect();
                if ys.is_empty() {
                    f32::INFINITY
                } else {
                    ys.iter().sum::<f32>() / ys.len() as f32
                }
            };
            avg(a)
                .partial_cmp(&avg(b))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| degree[b].cmp(&degree[a]))
                .then_with(|| model.tables[a].name.cmp(&model.tables[b].name))
        });
        for chunk in group.chunks(4) {
            let mut y = 0.0;
            for &idx in chunk {
                placed_y[idx] = Some(y + model.tables[idx].h * 0.5);
                y += model.tables[idx].h + GAP_Y;
            }
            cols.push(chunk.to_vec());
        }
    }
    let col_heights: Vec<f32> = cols
        .iter()
        .map(|col| {
            col.iter().map(|&i| model.tables[i].h).sum::<f32>()
                + GAP_Y * col.len().saturating_sub(1) as f32
        })
        .collect();
    let max_h = col_heights.iter().copied().fold(0.0_f32, f32::max);
    let mut x = 0.0;
    for (col_idx, col) in cols.iter().enumerate() {
        let mut y = ((max_h - col_heights[col_idx]) * 0.5).max(0.0);
        let mut col_w: f32 = 0.0;
        for &idx in col {
            model.tables[idx].x = x;
            model.tables[idx].y = y;
            y += model.tables[idx].h + GAP_Y;
            col_w = col_w.max(model.tables[idx].w);
        }
        x += col_w + GAP_X + 56.0;
    }
    // Place isolated (unconnected) tables in a clean compact row below the pipeline.
    let isolated: Vec<usize> = (0..n).filter(|&i| degree[i] == 0).collect();
    if !isolated.is_empty() {
        let grid_cols = (isolated.len() as f32).sqrt().ceil().max(1.0) as usize;
        let mut ix = 0.0;
        let mut iy = if cols.is_empty() { 0.0 } else { max_h + GAP_Y + 32.0 };
        let mut row_h: f32 = 0.0;
        for (pos, idx) in isolated.into_iter().enumerate() {
            if pos > 0 && pos % grid_cols == 0 {
                iy += row_h + GAP_Y;
                ix = 0.0;
                row_h = 0.0;
            }
            model.tables[idx].x = ix;
            model.tables[idx].y = iy;
            row_h = row_h.max(model.tables[idx].h);
            ix += model.tables[idx].w + GAP_X;
        }
    }
}

fn layout_snowflake(model: &mut Model) {
    let n = model.tables.len();
    if n <= 1 {
        layout_grid(model);
        return;
    }
    let mut degree = vec![0usize; n];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for edge in &model.edges {
        if edge.from_table < n && edge.to_table < n && edge.from_table != edge.to_table {
            degree[edge.from_table] += 1;
            degree[edge.to_table] += 1;
            adj[edge.from_table].push(edge.to_table);
            adj[edge.to_table].push(edge.from_table);
        }
    }
    // BFS from the highest-degree hub so related tables sit in neighboring sectors.
    let hub = (0..n)
        .max_by(|&a, &b| degree[a].cmp(&degree[b]).then_with(|| b.cmp(&a)))
        .unwrap_or(0);
    let mut visited = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let mut q = std::collections::VecDeque::new();
    visited[hub] = true;
    q.push_back(hub);
    while let Some(cur) = q.pop_front() {
        order.push(cur);
        let mut nbrs = adj[cur].clone();
        nbrs.sort_by(|&a, &b| degree[b].cmp(&degree[a]));
        for next in nbrs {
            if !visited[next] {
                visited[next] = true;
                q.push_back(next);
            }
        }
    }
    for i in 0..n {
        if !visited[i] {
            order.push(i);
        }
    }

    model.tables[hub].x = -model.tables[hub].w * 0.5;
    model.tables[hub].y = -model.tables[hub].h * 0.5;
    let rest = &order[1..];
    let ring1_cap = 6.min(rest.len());
    let ring_radius = |indices: &[usize], min_r: f32, tables: &[TableBox]| -> f32 {
        let perim: f32 = indices
            .iter()
            .map(|&i| tables[i].w.max(tables[i].h) + 56.0)
            .sum();
        (perim / (2.0 * std::f32::consts::PI)).max(min_r)
    };
    let place_ring = |indices: &[usize], radius: f32, tables: &mut [TableBox]| {
        let count = indices.len().max(1);
        for (i, &idx) in indices.iter().enumerate() {
            let angle = (i as f32 / count as f32) * 2.0 * std::f32::consts::PI
                - std::f32::consts::FRAC_PI_2;
            tables[idx].x = radius * angle.cos() - tables[idx].w * 0.5;
            tables[idx].y = radius * angle.sin() - tables[idx].h * 0.5;
        }
    };
    let hub_r = model.tables[hub].w.max(model.tables[hub].h) * 0.5;
    let mut r1 = hub_r + 220.0;
    if ring1_cap > 0 {
        r1 = ring_radius(&rest[..ring1_cap], hub_r + 220.0, &model.tables);
        place_ring(&rest[..ring1_cap], r1, &mut model.tables);
    }
    if rest.len() > ring1_cap {
        let outer = &rest[ring1_cap..];
        let r2 = ring_radius(outer, r1 + 300.0, &model.tables);
        place_ring(outer, r2, &mut model.tables);
    }
    resolve_overlaps(model, 48.0, 36.0);
    normalize_origin(model);
}

fn resolve_overlaps(model: &mut Model, pad_x: f32, pad_y: f32) {
    let n = model.tables.len();
    for _ in 0..24 {
        let mut moved = false;
        for i in 0..n {
            for j in (i + 1)..n {
                let ix = model.tables[i].x + model.tables[i].w * 0.5;
                let iy = model.tables[i].y + model.tables[i].h * 0.5;
                let jx = model.tables[j].x + model.tables[j].w * 0.5;
                let jy = model.tables[j].y + model.tables[j].h * 0.5;
                let ox = (model.tables[i].w + model.tables[j].w) * 0.5 + pad_x - (ix - jx).abs();
                let oy = (model.tables[i].h + model.tables[j].h) * 0.5 + pad_y - (iy - jy).abs();
                if ox > 0.0 && oy > 0.0 {
                    moved = true;
                    if ox < oy {
                        let sign = if ix <= jx { -1.0 } else { 1.0 };
                        model.tables[i].x += sign * ox * 0.5;
                        model.tables[j].x -= sign * ox * 0.5;
                    } else {
                        let sign = if iy <= jy { -1.0 } else { 1.0 };
                        model.tables[i].y += sign * oy * 0.5;
                        model.tables[j].y -= sign * oy * 0.5;
                    }
                }
            }
        }
        if !moved {
            break;
        }
    }
}

fn normalize_origin(model: &mut Model) {
    if model.tables.is_empty() {
        return;
    }
    let min_x = model
        .tables
        .iter()
        .map(|t| t.x)
        .fold(f32::INFINITY, f32::min);
    let min_y = model
        .tables
        .iter()
        .map(|t| t.y)
        .fold(f32::INFINITY, f32::min);
    for table in &mut model.tables {
        table.x -= min_x;
        table.y -= min_y;
    }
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

fn column_visual_y(model: &Model, table_idx: usize, col_idx: usize) -> f32 {
    let table = &model.tables[table_idx];
    match model.detail {
        DetailMode::TablesOnly => table.y + HEADER_H * 0.5,
        DetailMode::KeysOnly => {
            let vis = visible_columns(model, table_idx);
            let row = vis.iter().position(|(idx, _)| *idx == col_idx).unwrap_or(0);
            column_anchor_y(table, row)
        }
        DetailMode::Full | DetailMode::ColumnsOnly => column_anchor_y(table, col_idx),
    }
}

fn relation_lines_for(model: &Model, edge: &Edge) -> RelationLines {
    let from = &model.tables[edge.from_table];
    let to = &model.tables[edge.to_table];
    let many = column_visual_y(model, edge.from_table, edge.from_col);
    let one_y = column_visual_y(model, edge.to_table, edge.to_col);
    relation_lines_at(from, many, to, one_y)
}

#[cfg(test)]
fn relation_lines(from: &TableBox, from_col: usize, to: &TableBox, to_col: usize) -> RelationLines {
    let many = column_anchor_y(from, from_col);
    let one_y = column_anchor_y(to, to_col);
    relation_lines_at(from, many, to, one_y)
}

fn relation_lines_at(from: &TableBox, many: f32, to: &TableBox, one_y: f32) -> RelationLines {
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
    let min_x = model
        .tables
        .iter()
        .map(|t| t.x)
        .fold(f32::INFINITY, f32::min)
        .min(0.0);
    let min_y = model
        .tables
        .iter()
        .map(|t| t.y)
        .fold(f32::INFINITY, f32::min)
        .min(0.0);
    let ox = -min_x;
    let oy = -min_y;
    let width = ((model.width.max(32.0)) as u32 * scale).clamp(32, 4096);
    let height = ((model.height.max(32.0)) as u32 * scale).clamp(32, 4096);
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 3];
    fill(&mut pixels, width, 0x1e, 0x1e, 0x1e);
    for (table_idx, table) in model.tables.iter().enumerate() {
        let x = ((table.x + ox) * scale as f32) as i32;
        let y = ((table.y + oy) * scale as f32) as i32;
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
        for (vis_idx, (_, column)) in visible_columns(model, table_idx).into_iter().enumerate() {
            let cy =
                y + (HEADER_H as i32) * scale as i32 + vis_idx as i32 * (ROW_H as i32) * scale as i32;
            let color = if column.pk {
                [0xf0, 0xc1, 0x4d]
            } else {
                [0xde, 0xde, 0xde]
            };
            let mark = if column.pk { "PK " } else { "   " };
            let text_line = if model.detail == DetailMode::ColumnsOnly {
                format!("{mark}{}", column.name)
            } else {
                let type_name: String = column.type_name.chars().take(16).collect();
                format!("{mark}{}  {type_name}", column.name)
            };
            draw_text(
                &mut pixels,
                width,
                height,
                x + 8,
                cy,
                &text_line,
                color,
                scale,
            );
        }
    }
    for edge in &model.edges {
        if edge.from_table < model.tables.len() && edge.to_table < model.tables.len() {
            let mut lines = relation_lines_for(model, edge);
            lines.shaft[0].0 += ox;
            lines.shaft[0].1 += oy;
            lines.shaft[1].0 += ox;
            lines.shaft[1].1 += oy;
            for toe in &mut lines.toes {
                toe[0].0 += ox;
                toe[0].1 += oy;
                toe[1].0 += ox;
                toe[1].1 += oy;
            }
            lines.one[0].0 += ox;
            lines.one[0].1 += oy;
            lines.one[1].0 += ox;
            lines.one[1].1 += oy;
            paint_relation_png(
                &mut pixels,
                width,
                height,
                &lines,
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
        let connection_id = self
            .focus_id()
            .filter(|id| self.is_connected(*id))
            .or_else(|| self.selected.filter(|id| self.is_connected(*id)))
            .or_else(|| {
                self.live
                    .iter()
                    .find(|(_, live)| matches!(live.state, super::LiveState::Connected))
                    .map(|(id, _)| *id)
            });
        let Some(connection_id) = connection_id else {
            self.push_toast("Connect to a database before viewing the ER diagram.");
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

        // Focus existing ER Diagram tab in active or parked split panes if present.
        let mut found_in_active = self.tabs.iter().position(|tab| {
            tab.kind == super::TabKind::Diagram
                && tab.connection_id == Some(connection_id)
                && tab.schema == schema
        });
        if found_in_active.is_none() {
            for pane_idx in 0..self.panes.len() {
                if pane_idx == self.panes.active() {
                    continue;
                }
                if let Some(tab_idx) = self.panes.parked_items(pane_idx).0.iter().position(|tab| {
                    tab.kind == super::TabKind::Diagram
                        && tab.connection_id == Some(connection_id)
                        && tab.schema == schema
                }) {
                    self.panes
                        .focus(pane_idx, &mut self.tabs, &mut self.active_tab);
                    found_in_active = Some(tab_idx);
                    break;
                }
            }
        }
        if let Some(existing) = found_in_active {
            self.active_tab = existing;
            if self.diagram.as_ref().is_some_and(|s| {
                s.connection_id == connection_id
                    && s.schema == schema
                    && (s.model.is_some() || s.loading)
            }) {
                return;
            }
        } else {
            let id = self.alloc_tab_id();
            self.tabs.push(super::Tab {
                id,
                kind: super::TabKind::Diagram,
                title: format!("ER Diagram ({schema})"),
                connection_id: Some(connection_id),
                sql: String::new(),
                schema: schema.clone(),
                table: String::new(),
                limit: 300,
                offset: 0,
                request: 0,
                loading: false,
                error: None,
                result: None,
                message: String::new(),
                elapsed_ms: None,
                cursor: 0,
                file_path: None,
                row_limit: None,
                log: Vec::new(),
                count_request: 0,
                meta_request: 0,
                row_total: None,
                mode: super::TableMode::Data,
                meta: super::TableMeta::default(),
                filters: Vec::new(),
                applied_filters: Vec::new(),
                filters_open: false,
                columns_open: false,
                column_draft: Vec::new(),
                limit_open: false,
                limit_draft: "300".into(),
                offset_draft: String::new(),
                sort_column: None,
                sort_desc: true,
                known_columns: Vec::new(),
                hidden_columns: Vec::new(),
                pending: std::collections::HashMap::new(),
                pending_deletes: std::collections::HashSet::new(),
                pending_inserts: Vec::new(),
                pending_history: super::pending_history::PendingHistory::default(),
                pk_columns: Vec::new(),
                pk_known: false,
                pk_request: 0,
                column_meta: std::collections::HashMap::new(),
                structure_columns: Vec::new(),
                nullable_request: 0,
                held_edits: None,
                restore_held: false,
                pages: Vec::new(),
                active_page: 0,
                query_params: std::collections::HashMap::new(),
                quick_find: String::new(),
                quick_find_open: false,
            });
            self.active_tab = self.tabs.len() - 1;
        }
        let Some(sql) = column_sql_for(engine, &schema) else {
            self.push_toast("This engine has no ER diagram yet.");
            return;
        };
        self.diagram = Some(Session::new(connection_id, schema.clone(), engine));
        self.ctx.request_repaint();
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
            fit_diagram_view(session);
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
        fit_diagram_view(session);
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

    pub(super) fn show_diagram(&mut self) {}

    pub(super) fn diagram_view(&mut self, ui: &mut egui::Ui, index: usize) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let tab_conn = tab.connection_id;
        let tab_schema = tab.schema.clone();
        let needs_load = match self.diagram.as_ref() {
            Some(s) => Some(s.connection_id) != tab_conn || s.schema != tab_schema,
            None => true,
        };
        if needs_load {
            if let Some(cid) = tab_conn {
                if let Some(engine) = self.engine_of(cid) {
                    if let Some(sql) = column_sql_for(engine, &tab_schema) {
                        self.diagram = Some(Session::new(cid, tab_schema.clone(), engine));
                        self.run_side(
                            cid,
                            sql,
                            super::SideKind::DiagramColumns { schema: tab_schema },
                            20_000,
                        );
                    }
                }
            }
        }
        let mut export = false;
        let mut fit = false;
        let mut new_layout: Option<LayoutKind> = None;
        let mut new_detail: Option<DetailMode> = None;
        ui.add_space(4.0);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(8, 2))
            .show(ui, |ui| {
                let Some(session) = self.diagram.as_mut() else {
                    return;
                };
                let pal = theme::palette(ui.visuals().dark_mode);
                if session.loading || session.error.is_some() {
                    ui.horizontal(|ui| {
                        if session.loading {
                            ui.spinner();
                            ui.label("Loading schema and relationships…");
                        }
                        if let Some(error) = &session.error {
                            ui.label(rich_text_error(ui, error));
                        }
                    });
                    ui.add_space(4.0);
                }
                let total_avail = ui.available_size();
                let panel_w = if session.show_tables_panel && total_avail.x > 520.0 {
                    236.0
                } else {
                    0.0
                };
                let canvas_w = (total_avail.x - if panel_w > 0.0 { panel_w + 8.0 } else { 0.0 })
                    .max(260.0);
                let canvas_h = total_avail.y.max(300.0);
                let size = egui::vec2(canvas_w, canvas_h);
                session.last_canvas_size = size;

                let mut focus_table_idx: Option<usize> = None;
                let (rect, response) = ui.horizontal_top(|ui| {
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                    if panel_w > 0.0 {
                        ui.add_space(8.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(panel_w, canvas_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                egui::Frame::new()
                                    .fill(pal.elevated)
                                    .stroke(Stroke::new(1.0, pal.separator))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_min_size(egui::vec2(panel_w - 20.0, canvas_h - 20.0));
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new("Tables")
                                                    .font(theme::semi(13.5))
                                                    .color(pal.text),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.small_button("×").clicked() {
                                                        session.show_tables_panel = false;
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(6.0);
                                        ui.add(
                                            egui::TextEdit::singleline(&mut session.table_search)
                                                .desired_width(panel_w - 24.0)
                                                .hint_text("Search table…"),
                                        );
                                        ui.add_space(6.0);
                                        if let Some(model) = &session.model {
                                            let total = model.tables.len();
                                            let visible_cnt = model
                                                .tables
                                                .iter()
                                                .filter(|t| !session.hidden_tables.contains(&t.name))
                                                .count();
                                            ui.horizontal(|ui| {
                                                let trunc = if model.truncated { " · first 40" } else { "" };
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{} ({visible_cnt}/{total}{trunc})",
                                                        session.schema
                                                    ))
                                                    .font(theme::semi(12.0))
                                                    .color(pal.text_muted),
                                                );
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(egui::Align::Center),
                                                    |ui| {
                                                        let all_vis = visible_cnt == total;
                                                        if ui
                                                            .small_button(if all_vis {
                                                                "Hide All"
                                                            } else {
                                                                "Show All"
                                                            })
                                                            .clicked()
                                                        {
                                                            if all_vis {
                                                                for t in &model.tables {
                                                                    session
                                                                        .hidden_tables
                                                                        .insert(t.name.clone());
                                                                }
                                                            } else {
                                                                session.hidden_tables.clear();
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                            ui.separator();
                                            let query = session.table_search.trim().to_ascii_lowercase();
                                            let list_h = (ui.available_height() - 32.0).max(100.0);
                                            egui::ScrollArea::vertical()
                                                .id_salt("er-tables-panel-list")
                                                .max_height(list_h)
                                                .auto_shrink([false, false])
                                                .show(ui, |ui| {
                                                    for (t_idx, table) in model.tables.iter().enumerate()
                                                    {
                                                        if !query.is_empty()
                                                            && !table
                                                                .name
                                                                .to_ascii_lowercase()
                                                                .contains(&query)
                                                        {
                                                            continue;
                                                        }
                                                        let mut vis =
                                                            !session.hidden_tables.contains(&table.name);
                                                        ui.horizontal(|ui| {
                                                            if ui.checkbox(&mut vis, "").changed() {
                                                                if vis {
                                                                    session
                                                                        .hidden_tables
                                                                        .remove(&table.name);
                                                                } else {
                                                                    session
                                                                        .hidden_tables
                                                                        .insert(table.name.clone());
                                                                }
                                                            }
                                                            let lbl = egui::RichText::new(&table.name)
                                                                .size(12.5)
                                                                .color(if vis {
                                                                    pal.text
                                                                } else {
                                                                    pal.text_faint
                                                                });
                                                            if ui
                                                                .add(
                                                                    egui::Button::new(lbl)
                                                                        .frame(false),
                                                                )
                                                                .on_hover_text("Focus table")
                                                                .clicked()
                                                            {
                                                                if !vis {
                                                                    session
                                                                        .hidden_tables
                                                                        .remove(&table.name);
                                                                }
                                                                focus_table_idx = Some(t_idx);
                                                            }
                                                        });
                                                    }
                                                });
                                            if !session.hidden_tables.is_empty() {
                                                ui.add_space(4.0);
                                                if ui.button("Show All Tables").clicked() {
                                                    session.hidden_tables.clear();
                                                }
                                            }
                                        }
                                    });
                            },
                        );
                    }
                    (rect, response)
                }).inner;
                let zoom = session.zoom;
                let origin = rect.min + session.pan;

                let hit_table = |pos: Pos2, model: &Model| -> Option<usize> {
                    model.tables.iter().enumerate().rev().find_map(|(idx, table)| {
                        if session.hidden_tables.contains(&table.name) {
                            return None;
                        }
                        let box_rect = Rect::from_min_size(
                            origin + Vec2::new(table.x * zoom, table.y * zoom),
                            Vec2::new(table.w * zoom, table.h * zoom),
                        );
                        box_rect.contains(pos).then_some(idx)
                    })
                };

                if response.drag_started() {
                    if session.pan_mode {
                        session.dragging_table = None;
                    } else {
                        let press_pos = ui.input(|i| {
                            i.pointer
                                .press_origin()
                                .or_else(|| i.pointer.interact_pos())
                        });
                        session.dragging_table = press_pos.and_then(|pos| {
                            session.model.as_ref().and_then(|m| hit_table(pos, m))
                        });
                    }
                }
                if response.dragged() {
                    let delta = response.drag_delta();
                    if let Some(table_idx) = session.dragging_table {
                        if let Some(model) = session.model.as_mut() {
                            if let Some(table) = model.tables.get_mut(table_idx) {
                                table.x += delta.x / zoom;
                                table.y += delta.y / zoom;
                            }
                            recompute_bounds(model);
                        }
                    } else {
                        session.pan += delta;
                    }
                } else if response.drag_stopped() || !ui.input(|i| i.pointer.any_down()) {
                    session.dragging_table = None;
                }
                if let Some(t_idx) = focus_table_idx {
                    if let Some(table) = session.model.as_ref().and_then(|m| m.tables.get(t_idx)) {
                        let cx = (table.x + table.w * 0.5) * zoom;
                        let cy = (table.y + table.h * 0.5) * zoom;
                        session.pan = Vec2::new(size.x * 0.5 - cx, size.y * 0.5 - cy);
                    }
                }

                if session.dragging_table.is_some() || (session.pan_mode && response.dragged()) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if response.hovered() {
                    let hover_pos = ui.input(|i| i.pointer.hover_pos());
                    let over_table = !session.pan_mode
                        && hover_pos.is_some_and(|pos| {
                            session
                                .model
                                .as_ref()
                                .is_some_and(|m| hit_table(pos, m).is_some())
                        });
                    if session.pan_mode || over_table {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                    }
                    let pinch = ui.input(|input| input.zoom_delta());
                    let scroll = ui.input(|input| input.smooth_scroll_delta.y);
                    let factor = if (pinch - 1.0).abs() > 0.001 {
                        pinch
                    } else if scroll.abs() > 0.0 {
                        (scroll * 0.003).exp()
                    } else {
                        1.0
                    };
                    if (factor - 1.0).abs() > 0.0001 {
                        session.target_zoom = (session.target_zoom * factor).clamp(0.2, 3.0);
                        session.zoom_anchor = hover_pos
                            .map(|p| p - rect.min)
                            .unwrap_or_else(|| size * 0.5);
                    }
                }
                if (session.target_zoom - session.zoom).abs() > 0.0005 {
                    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.05);
                    let t = 1.0 - (-20.0 * dt).exp();
                    let old_zoom = session.zoom;
                    let new_zoom = old_zoom + (session.target_zoom - old_zoom) * t;
                    let anchor = session.zoom_anchor;
                    session.pan = anchor - (anchor - session.pan) * (new_zoom / old_zoom.max(0.01));
                    session.zoom = new_zoom;
                    ui.ctx().request_repaint();
                } else if (session.target_zoom - session.zoom).abs() > 0.0 {
                    let old_zoom = session.zoom;
                    let new_zoom = session.target_zoom;
                    let anchor = session.zoom_anchor;
                    session.pan = anchor - (anchor - session.pan) * (new_zoom / old_zoom.max(0.01));
                    session.zoom = new_zoom;
                }
                let pal = theme::palette(ui.visuals().dark_mode);
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(6), pal.canvas);
                let mut canvas_painter = ui.painter().clone();
                canvas_painter.set_clip_rect(rect.shrink(1.0));
                if session.show_grid {
                    draw_dot_grid(&canvas_painter, rect, session.pan, zoom, pal.separator);
                }
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(6),
                    Stroke::new(1.0, pal.separator),
                    egui::StrokeKind::Inside,
                );
                let hovered_table = if session.dragging_table.is_none() && response.hovered() {
                    ui.input(|i| i.pointer.hover_pos())
                        .and_then(|pos| session.model.as_ref().and_then(|m| hit_table(pos, m)))
                } else {
                    None
                };
                if session.loading && session.model.is_none() {
                    let center = rect.center();
                    let box_rect = Rect::from_center_size(center, Vec2::new(240.0, 48.0));
                    canvas_painter.rect_filled(box_rect, CornerRadius::same(8), pal.elevated);
                    canvas_painter.rect_stroke(
                        box_rect,
                        CornerRadius::same(8),
                        Stroke::new(1.0, pal.separator),
                        egui::StrokeKind::Inside,
                    );
                    canvas_painter.text(
                        center,
                        Align2::CENTER_CENTER,
                        format!("Loading ER diagram ({})…", session.schema),
                        theme::semi(13.0),
                        pal.text,
                    );
                }
                if let Some(model) = &session.model {
                    let origin = rect.min + session.pan;
                    let painter = canvas_painter;
                    let active_table = session.dragging_table.or(hovered_table);

                    // Draw relationship connectors behind cards (skip edges to/from hidden tables).
                    for edge in &model.edges {
                        if edge.from_table < model.tables.len()
                            && edge.to_table < model.tables.len()
                        {
                            if session.hidden_tables.contains(&model.tables[edge.from_table].name)
                                || session.hidden_tables.contains(&model.tables[edge.to_table].name)
                            {
                                continue;
                            }
                            let connected = session.highlight_relationships
                                || active_table
                                    .is_some_and(|t| t == edge.from_table || t == edge.to_table);
                            let color = if connected {
                                pal.accent
                            } else {
                                pal.text_muted.linear_multiply(0.7)
                            };
                            let stroke = Stroke::new(if connected { 1.8 } else { 1.3 }, color);
                            paint_orthogonal_edge(
                                &painter,
                                model,
                                edge,
                                origin,
                                zoom,
                                stroke,
                                connected,
                            );
                        }
                    }

                    let fk_cols: std::collections::HashSet<(usize, usize)> = model
                        .edges
                        .iter()
                        .map(|e| (e.from_table, e.from_col))
                        .collect();

                    for (table_idx, table) in model.tables.iter().enumerate() {
                        if session.hidden_tables.contains(&table.name) {
                            continue;
                        }
                        let box_rect = Rect::from_min_size(
                            origin + Vec2::new(table.x * zoom, table.y * zoom),
                            Vec2::new(table.w * zoom, table.h * zoom),
                        );
                        let is_active = active_table == Some(table_idx);
                        let shadow_rect = Rect::from_min_size(
                            box_rect.min + Vec2::new(0.0, 3.0 * zoom),
                            box_rect.size(),
                        );
                        painter.rect_filled(
                            shadow_rect,
                            CornerRadius::same(6),
                            egui::Color32::from_black_alpha(48),
                        );
                        painter.rect_filled(box_rect, CornerRadius::same(6), pal.elevated);
                        let header = Rect::from_min_size(
                            box_rect.min,
                            Vec2::new(box_rect.width(), HEADER_H * zoom),
                        );
                        painter.rect_filled(
                            header,
                            CornerRadius {
                                nw: 6,
                                ne: 6,
                                sw: 0,
                                se: 0,
                            },
                            pal.accent,
                        );
                        painter.rect_stroke(
                            box_rect,
                            CornerRadius::same(6),
                            Stroke::new(
                                if is_active { 1.75 } else { 1.0 },
                                if is_active { pal.accent } else { pal.separator },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        painter.text(
                            header.left_center() + Vec2::new(10.0 * zoom, 0.0),
                            Align2::LEFT_CENTER,
                            &table.name,
                            theme::semi((13.0 * zoom).clamp(5.0, 32.0)),
                            egui::Color32::WHITE,
                        );
                        for (vis_idx, (col_idx, column)) in
                            visible_columns(model, table_idx).into_iter().enumerate()
                        {
                            let row_top = box_rect.min.y
                                + (HEADER_H + ROW_H * vis_idx as f32) * zoom;
                            let row_rect = Rect::from_min_size(
                                Pos2::new(box_rect.min.x + 1.0, row_top),
                                Vec2::new((box_rect.width() - 2.0).max(0.0), ROW_H * zoom),
                            );
                            let is_fk = fk_cols.contains(&(table_idx, col_idx));
                            let row_highlighted = (session.highlight_relationships
                                && (column.pk || is_fk))
                                || active_table.is_some_and(|active| {
                                    active == table_idx && (column.pk || is_fk)
                                        || model.edges.iter().any(|e| {
                                            (e.from_table == active
                                                && e.to_table == table_idx
                                                && e.to_col == col_idx)
                                                || (e.to_table == active
                                                    && e.from_table == table_idx
                                                    && e.from_col == col_idx)
                                        })
                                });
                            if row_highlighted {
                                painter.rect_filled(
                                    row_rect,
                                    CornerRadius::ZERO,
                                    pal.accent.linear_multiply(0.18),
                                );
                            } else if vis_idx % 2 == 1 {
                                painter.rect_filled(
                                    row_rect,
                                    CornerRadius::ZERO,
                                    pal.canvas.linear_multiply(0.35),
                                );
                            }
                            let y = row_rect.center().y;
                            let mut text_x = box_rect.min.x + 8.0 * zoom;
                            if column.pk || is_fk {
                                let (badge, badge_color) = if column.pk {
                                    ("PK", pal.ok)
                                } else {
                                    ("FK", pal.accent)
                                };
                                let badge_w = 20.0 * zoom;
                                let badge_h = 13.0 * zoom;
                                let badge_rect = Rect::from_center_size(
                                    Pos2::new(text_x + badge_w * 0.5, y),
                                    Vec2::new(badge_w, badge_h),
                                );
                                painter.rect_filled(
                                    badge_rect,
                                    CornerRadius::same(3),
                                    badge_color.linear_multiply(0.22),
                                );
                                painter.text(
                                    badge_rect.center(),
                                    Align2::CENTER_CENTER,
                                    badge,
                                    theme::semi((9.0 * zoom).clamp(7.0, 12.0)),
                                    badge_color,
                                );
                                text_x = badge_rect.right() + 5.0 * zoom;
                            }
                            painter.text(
                                Pos2::new(text_x, y),
                                Align2::LEFT_CENTER,
                                &column.name,
                                theme::mono((11.5 * zoom).clamp(4.0, 28.0)),
                                if column.pk { pal.ok } else { pal.text },
                            );
                            if model.detail != DetailMode::ColumnsOnly {
                                let type_name: String = column.type_name.chars().take(18).collect();
                                painter.text(
                                    Pos2::new(box_rect.max.x - 8.0 * zoom, y),
                                    Align2::RIGHT_CENTER,
                                    type_name,
                                    theme::ui((10.5 * zoom).clamp(4.0, 26.0)),
                                    pal.text_muted,
                                );
                            }
                        }
                    }
                }

                // Minimap (bottom-left above the floating control pill).
                if session.show_minimap && session.model.is_some() {
                    let mm_size = Vec2::new(164.0, 102.0);
                    let mm_rect = Rect::from_min_size(
                        Pos2::new(rect.min.x + 14.0, rect.max.y - 62.0 - mm_size.y),
                        mm_size,
                    );
                    paint_minimap(ui, mm_rect, rect.size(), session, pal);
                }

                // Bottom-left floating pill: Zoom (- 100% +), Fit, Hand/Pan, Minimap.
                let left_pill_rect = Rect::from_min_size(
                    Pos2::new(rect.min.x + 14.0, rect.max.y - 52.0),
                    Vec2::new(238.0, 38.0),
                );
                paint_floating_pill(ui, left_pill_rect, pal, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if pill_icon_btn(ui, "−", "Zoom out", false, pal).clicked() {
                        session.target_zoom = (session.target_zoom / 1.15).clamp(0.2, 3.0);
                        session.zoom_anchor = session.last_canvas_size * 0.5;
                    }
                    ui.label(
                        egui::RichText::new(format!("{:.0}%", session.target_zoom * 100.0))
                            .font(theme::semi(12.5))
                            .color(pal.text),
                    );
                    if pill_icon_btn(ui, "+", "Zoom in", false, pal).clicked() {
                        session.target_zoom = (session.target_zoom * 1.15).clamp(0.2, 3.0);
                        session.zoom_anchor = session.last_canvas_size * 0.5;
                    }
                    ui.separator();
                    if pill_draw_btn(ui, "Fit to screen", false, pal, draw_fit_icon).clicked() {
                        fit = true;
                    }
                    if pill_draw_btn(ui, "Pan mode (Hand)", session.pan_mode, pal, draw_hand_icon)
                        .clicked()
                    {
                        session.pan_mode = !session.pan_mode;
                    }
                    if pill_draw_btn(
                        ui,
                        "Toggle minimap",
                        session.show_minimap,
                        pal,
                        draw_minimap_icon,
                    )
                    .clicked()
                    {
                        session.show_minimap = !session.show_minimap;
                    }
                });

                // Bottom-right floating pill: Layout, Line style, # Snap, Search/Tables, Export PNG.
                let right_pill_w = 248.0;
                let right_pill_rect = Rect::from_min_size(
                    Pos2::new(rect.max.x - right_pill_w - 14.0, rect.max.y - 52.0),
                    Vec2::new(right_pill_w, 38.0),
                );
                paint_floating_pill(ui, right_pill_rect, pal, |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let layout_resp = pill_draw_btn(
                        ui,
                        "Layout & detail format",
                        false,
                        pal,
                        draw_layout_icon,
                    );
                    egui::Popup::menu(&layout_resp)
                        .align(egui::RectAlign::TOP_START)
                        .width(336.0)
                        .show(|ui| {
                            ui.set_min_width(316.0);
                            ui.spacing_mut().item_spacing.y = 4.0;
                            ui.label(
                                egui::RichText::new("Choose auto arrange algorithm")
                                    .font(theme::semi(13.5))
                                    .color(pal.text),
                            );
                            ui.separator();
                            for kind in LayoutKind::ALL {
                                let selected = session.layout == kind;
                                let opt_id = ui.scope_id().with(("arrange-opt", kind.shortcut()));
                                let was_hovered =
                                    ui.data(|d| d.get_temp::<bool>(opt_id).unwrap_or(false));
                                let bg = if selected {
                                    pal.selection.linear_multiply(0.35)
                                } else if was_hovered {
                                    pal.hover
                                } else {
                                    egui::Color32::TRANSPARENT
                                };
                                let frame_resp = egui::Frame::new()
                                    .fill(bg)
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.set_width(292.0);
                                        ui.horizontal_top(|ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(256.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(kind.label())
                                                            .font(theme::semi(13.0))
                                                            .color(pal.text),
                                                    )
                                                    .selectable(false),
                                                );
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(kind.description())
                                                            .size(11.5)
                                                            .color(pal.text_muted),
                                                    )
                                                    .wrap()
                                                    .selectable(false),
                                                );
                                            });
                                            let (badge, _) = ui.allocate_exact_size(
                                                Vec2::new(22.0, 22.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                badge,
                                                CornerRadius::same(4),
                                                pal.canvas,
                                            );
                                            ui.painter().rect_stroke(
                                                badge,
                                                CornerRadius::same(4),
                                                Stroke::new(1.0, pal.separator),
                                                egui::StrokeKind::Inside,
                                            );
                                            ui.painter().text(
                                                badge.center(),
                                                Align2::CENTER_CENTER,
                                                kind.shortcut(),
                                                theme::semi(11.0),
                                                pal.text_muted,
                                            );
                                        });
                                    });
                                let row_resp = ui
                                    .interact(frame_resp.response.rect, opt_id, Sense::click())
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                ui.data_mut(|d| d.insert_temp(opt_id, row_resp.hovered()));
                                if row_resp.clicked() {
                                    new_layout = Some(kind);
                                    ui.close();
                                }
                            }
                            ui.separator();
                            ui.label(
                                egui::RichText::new("Detail format")
                                    .font(theme::semi(12.0))
                                    .color(pal.text_muted),
                            );
                            let cur_detail = session
                                .model
                                .as_ref()
                                .map(|m| m.detail)
                                .unwrap_or(DetailMode::Full);
                            ui.horizontal_wrapped(|ui| {
                                for mode in DetailMode::ALL {
                                    if ui
                                        .selectable_label(cur_detail == mode, mode.label())
                                        .clicked()
                                    {
                                        new_detail = Some(mode);
                                        ui.close();
                                    }
                                }
                            });
                        });

                    if pill_draw_btn(
                        ui,
                        "Highlight all relationships",
                        session.highlight_relationships,
                        pal,
                        draw_line_style_icon,
                    )
                    .clicked()
                    {
                        session.highlight_relationships = !session.highlight_relationships;
                    }

                    if pill_draw_btn(
                        ui,
                        "Show/hide background grid",
                        session.show_grid,
                        pal,
                        draw_grid_icon,
                    )
                    .clicked()
                    {
                        session.show_grid = !session.show_grid;
                    }
                    ui.separator();
                    if pill_draw_btn(
                        ui,
                        "Toggle Tables panel",
                        session.show_tables_panel,
                        pal,
                        draw_search_icon,
                    )
                    .clicked()
                    {
                        session.show_tables_panel = !session.show_tables_panel;
                    }
                    if pill_text_btn(ui, "Export", "Export diagram as PNG", pal).clicked() {
                        export = true;
                    }
                });
            });
        if let Some(session) = self.diagram.as_mut() {
            if let Some(kind) = new_layout {
                session.layout = kind;
                if let Some(model) = session.model.as_mut() {
                    apply_layout(model, kind);
                }
                fit = true;
            }
            if let Some(detail) = new_detail {
                if let Some(model) = session.model.as_mut() {
                    model.detail = detail;
                    update_table_sizes(model);
                    recompute_bounds(model);
                }
            }
            if fit {
                fit_diagram_view(session);
            }
        }
        if export {
            self.export_diagram_png();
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

fn paint_floating_pill(
    ui: &mut egui::Ui,
    rect: Rect,
    pal: theme::Palette,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let shadow = Rect::from_min_size(rect.min + Vec2::new(0.0, 2.0), rect.size());
    ui.painter().rect_filled(
        shadow,
        CornerRadius::same(10),
        egui::Color32::from_black_alpha(64),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), pal.elevated);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, pal.separator),
        egui::StrokeKind::Inside,
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(8.0, 4.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    contents(&mut child);
}

fn pill_icon_btn(
    ui: &mut egui::Ui,
    text: &str,
    tip: &str,
    active: bool,
    pal: theme::Palette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::click());
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal.accent.linear_multiply(0.22));
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal.hover);
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::semi(14.0),
        if active { pal.accent } else { pal.text },
    );
    response.on_hover_text(tip)
}

fn pill_text_btn(
    ui: &mut egui::Ui,
    text: &str,
    tip: &str,
    pal: theme::Palette,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(54.0, 28.0), Sense::click());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(6),
        if response.hovered() {
            pal.accent.linear_multiply(0.9)
        } else {
            pal.accent
        },
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::semi(12.0),
        egui::Color32::WHITE,
    );
    response.on_hover_text(tip)
}

fn pill_draw_btn(
    ui: &mut egui::Ui,
    tip: &str,
    active: bool,
    pal: theme::Palette,
    draw: impl FnOnce(&egui::Painter, Rect, egui::Color32),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::click());
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal.accent.linear_multiply(0.22));
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), pal.hover);
    }
    draw(
        ui.painter(),
        rect.shrink(6.0),
        if active { pal.accent } else { pal.text },
    );
    response.on_hover_text(tip)
}

fn draw_fit_icon(p: &egui::Painter, r: Rect, c: egui::Color32) {
    let s = Stroke::new(1.5, c);
    let len = 4.5;
    for (corner, dx, dy) in [
        (r.left_top(), 1.0, 1.0),
        (r.right_top(), -1.0, 1.0),
        (r.left_bottom(), 1.0, -1.0),
        (r.right_bottom(), -1.0, -1.0),
    ] {
        p.line_segment([corner, corner + Vec2::new(dx * len, 0.0)], s);
        p.line_segment([corner, corner + Vec2::new(0.0, dy * len)], s);
    }
}

fn draw_hand_icon(p: &egui::Painter, r: Rect, c: egui::Color32) {
    let s = Stroke::new(1.4, c);
    let palm = Rect::from_min_max(
        Pos2::new(r.center().x - 4.5, r.center().y - 1.0),
        Pos2::new(r.center().x + 4.5, r.bottom()),
    );
    p.rect_stroke(palm, CornerRadius::same(3), s, egui::StrokeKind::Inside);
    for dx in [-3.2_f32, -1.0, 1.2, 3.4] {
        p.line_segment(
            [
                Pos2::new(r.center().x + dx, r.top() + 1.0),
                Pos2::new(r.center().x + dx, palm.top() + 1.0),
            ],
            s,
        );
    }
}

fn draw_minimap_icon(p: &egui::Painter, r: Rect, c: egui::Color32) {
    let s = Stroke::new(1.4, c);
    p.rect_stroke(r, CornerRadius::same(2), s, egui::StrokeKind::Inside);
    let mini = Rect::from_min_max(r.center(), r.max - Vec2::new(2.0, 2.0));
    p.rect_filled(mini, CornerRadius::same(1), c);
}

fn draw_layout_icon(p: &egui::Painter, r: Rect, c: egui::Color32) {
    let s = Stroke::new(1.4, c);
    let b1 = Rect::from_min_size(r.min, Vec2::new(5.5, 5.5));
    let b2 = Rect::from_min_size(Pos2::new(r.max.x - 5.5, r.min.y), Vec2::new(5.5, 5.5));
    let b3 = Rect::from_min_size(Pos2::new(r.min.x, r.max.y - 5.5), Vec2::new(5.5, 5.5));
    let b4 = Rect::from_min_size(r.max - Vec2::new(5.5, 5.5), Vec2::new(5.5, 5.5));
    for b in [b1, b2, b3, b4] {
        p.rect_stroke(b, CornerRadius::same(1), s, egui::StrokeKind::Inside);
    }
    p.line_segment([b1.center(), b4.center()], s);
}

fn draw_line_style_icon(p: &egui::Painter, r: Rect, c: egui::Color32) {
    let s = Stroke::new(1.4, c);
    let a = Rect::from_min_size(r.min, Vec2::new(4.5, 4.5));
    let b = Rect::from_min_size(r.max - Vec2::new(4.5, 4.5), Vec2::new(4.5, 4.5));
    p.rect_stroke(a, CornerRadius::same(1), s, egui::StrokeKind::Inside);
    p.rect_stroke(b, CornerRadius::same(1), s, egui::StrokeKind::Inside);
    let m1 = Pos2::new(r.center().x, a.center().y);
    let m2 = Pos2::new(r.center().x, b.center().y);
    p.line_segment([Pos2::new(a.right(), a.center().y), m1], s);
    p.line_segment([m1, m2], s);
    p.line_segment([m2, Pos2::new(b.left(), b.center().y)], s);
}

fn draw_grid_icon(p: &egui::Painter, r: Rect, c: egui::Color32) {
    let s = Stroke::new(1.5, c);
    let x1 = r.left() + r.width() * 0.32;
    let x2 = r.left() + r.width() * 0.68;
    let y1 = r.top() + r.height() * 0.32;
    let y2 = r.top() + r.height() * 0.68;
    p.line_segment([Pos2::new(x1, r.top() + 1.0), Pos2::new(x1, r.bottom() - 1.0)], s);
    p.line_segment([Pos2::new(x2, r.top() + 1.0), Pos2::new(x2, r.bottom() - 1.0)], s);
    p.line_segment([Pos2::new(r.left() + 1.0, y1), Pos2::new(r.right() - 1.0, y1)], s);
    p.line_segment([Pos2::new(r.left() + 1.0, y2), Pos2::new(r.right() - 1.0, y2)], s);
}

fn draw_search_icon(p: &egui::Painter, r: Rect, c: egui::Color32) {
    let s = Stroke::new(1.5, c);
    let center = r.center() - Vec2::new(1.5, 1.5);
    let rad = r.width().min(r.height()) * 0.34;
    p.circle_stroke(center, rad, s);
    p.line_segment(
        [
            center + Vec2::splat(rad * 0.72),
            r.right_bottom() - Vec2::splat(1.0),
        ],
        s,
    );
}

fn paint_minimap(
    ui: &mut egui::Ui,
    mm_rect: Rect,
    canvas_size: Vec2,
    session: &mut Session,
    pal: theme::Palette,
) {
    let Some(model) = session.model.as_ref() else {
        return;
    };
    let shadow = Rect::from_min_size(mm_rect.min + Vec2::new(0.0, 2.0), mm_rect.size());
    ui.painter().rect_filled(
        shadow,
        CornerRadius::same(8),
        egui::Color32::from_black_alpha(64),
    );
    ui.painter()
        .rect_filled(mm_rect, CornerRadius::same(8), pal.elevated);
    ui.painter().rect_stroke(
        mm_rect,
        CornerRadius::same(8),
        Stroke::new(1.0, pal.separator),
        egui::StrokeKind::Inside,
    );

    let visible: Vec<&TableBox> = model
        .tables
        .iter()
        .filter(|t| !session.hidden_tables.contains(&t.name))
        .collect();
    if visible.is_empty() {
        return;
    }
    let min_x = visible.iter().map(|t| t.x).fold(f32::INFINITY, f32::min);
    let min_y = visible.iter().map(|t| t.y).fold(f32::INFINITY, f32::min);
    let max_x = visible
        .iter()
        .map(|t| t.x + t.w)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = visible
        .iter()
        .map(|t| t.y + t.h)
        .fold(f32::NEG_INFINITY, f32::max);
    let world_w = (max_x - min_x).max(1.0);
    let world_h = (max_y - min_y).max(1.0);
    let inner = mm_rect.shrink(8.0);
    let scale = (inner.width() / world_w).min(inner.height() / world_h);
    let ox = inner.min.x + (inner.width() - world_w * scale) * 0.5;
    let oy = inner.min.y + (inner.height() - world_h * scale) * 0.5;

    let mut painter = ui.painter().clone();
    painter.set_clip_rect(mm_rect.shrink(2.0));
    for t in &visible {
        let r = Rect::from_min_size(
            Pos2::new(ox + (t.x - min_x) * scale, oy + (t.y - min_y) * scale),
            Vec2::new((t.w * scale).max(3.0), (t.h * scale).max(2.0)),
        );
        painter.rect_filled(r, CornerRadius::same(1), pal.text_muted.linear_multiply(0.5));
    }

    // Current viewport indicator
    let vp_min_x = -session.pan.x / session.zoom;
    let vp_min_y = -session.pan.y / session.zoom;
    let vp_w = canvas_size.x / session.zoom;
    let vp_h = canvas_size.y / session.zoom;
    let vp_rect = Rect::from_min_size(
        Pos2::new(
            ox + (vp_min_x - min_x) * scale,
            oy + (vp_min_y - min_y) * scale,
        ),
        Vec2::new(vp_w * scale, vp_h * scale),
    );
    painter.rect_stroke(
        vp_rect,
        CornerRadius::same(2),
        Stroke::new(1.2, pal.accent),
        egui::StrokeKind::Inside,
    );

    let resp = ui.interact(
        mm_rect,
        ui.scope_id().with("er-minimap"),
        Sense::click_and_drag(),
    );
    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let world_x = (pos.x - ox) / scale + min_x;
            let world_y = (pos.y - oy) / scale + min_y;
            session.pan = Vec2::new(
                canvas_size.x * 0.5 - world_x * session.zoom,
                canvas_size.y * 0.5 - world_y * session.zoom,
            );
        }
    }
}

fn draw_dot_grid(
    painter: &egui::Painter,
    rect: Rect,
    pan: Vec2,
    zoom: f32,
    color: egui::Color32,
) {
    let step = (20.0 * zoom).max(12.0);
    let dot_color = color.linear_multiply(0.45);
    let start_x = rect.min.x + pan.x.rem_euclid(step);
    let start_y = rect.min.y + pan.y.rem_euclid(step);
    let mut y = start_y;
    while y < rect.max.y {
        let mut x = start_x;
        while x < rect.max.x {
            painter.circle_filled(Pos2::new(x, y), 1.0, dot_color);
            x += step;
        }
        y += step;
    }
}

fn draw_segment_dots(
    painter: &egui::Painter,
    a: Pos2,
    b: Pos2,
    step: f32,
    radius: f32,
    color: egui::Color32,
) {
    let delta = b - a;
    let len = delta.length();
    if len < step * 0.6 {
        return;
    }
    let dir = delta / len;
    let mut d = step * 0.5;
    while d < len - step * 0.25 {
        painter.circle_filled(a + dir * d, radius, color);
        d += step;
    }
}

fn paint_orthogonal_edge(
    painter: &egui::Painter,
    model: &Model,
    edge: &Edge,
    origin: Pos2,
    zoom: f32,
    stroke: Stroke,
    highlighted: bool,
) {
    let from = &model.tables[edge.from_table];
    let to = &model.tables[edge.to_table];
    let many_y = column_visual_y(model, edge.from_table, edge.from_col);
    let one_y = column_visual_y(model, edge.to_table, edge.to_col);
    let from_cx = from.x + from.w * 0.5;
    let to_cx = to.x + to.w * 0.5;
    let (many_x, many_dir, one_x, one_dir) = if from_cx >= to_cx {
        (from.x, -1.0_f32, to.x + to.w, 1.0_f32)
    } else {
        (from.x + from.w, 1.0_f32, to.x, -1.0_f32)
    };
    let pt = |x: f32, y: f32| origin + Vec2::new(x * zoom, y * zoom);
    let stub = 14.0;
    let p0 = pt(many_x, many_y);
    let p1 = pt(many_x + many_dir * stub, many_y);
    let p4 = pt(one_x, one_y);
    let p3 = pt(one_x + one_dir * stub, one_y);
    let mid_x = ((many_x + many_dir * stub) + (one_x + one_dir * stub)) * 0.5;
    let pm1 = pt(mid_x, many_y);
    let pm2 = pt(mid_x, one_y);
    if highlighted {
        let glow = Stroke::new(5.0, stroke.color.linear_multiply(0.18));
        painter.line_segment([p1, pm1], glow);
        painter.line_segment([pm1, pm2], glow);
        painter.line_segment([pm2, p3], glow);
        painter.line_segment([p3, p4], glow);
    }
    painter.line_segment([p1, pm1], stroke);
    painter.line_segment([pm1, pm2], stroke);
    painter.line_segment([pm2, p3], stroke);
    painter.line_segment([p3, p4], stroke);
    if highlighted {
        let step = (20.0 * zoom).max(12.0);
        let dot_r = (2.0 * zoom).clamp(1.4, 3.0);
        draw_segment_dots(painter, p1, pm1, step, dot_r, stroke.color);
        draw_segment_dots(painter, pm1, pm2, step, dot_r, stroke.color);
        draw_segment_dots(painter, pm2, p3, step, dot_r, stroke.color);
    }
    // Crow's foot + "*" on the referencing ("many") side.
    let spread = 5.0 * zoom;
    painter.line_segment([p1, p0], stroke);
    painter.line_segment([p1, Pos2::new(p0.x, p0.y - spread)], stroke);
    painter.line_segment([p1, Pos2::new(p0.x, p0.y + spread)], stroke);
    painter.text(
        Pos2::new(p0.x + many_dir * 7.0 * zoom, p0.y - 8.0 * zoom),
        Align2::CENTER_CENTER,
        "*",
        theme::semi((11.0 * zoom).clamp(7.0, 14.0)),
        stroke.color,
    );
    // "One" bar + "1" on the referenced side.
    let bar = 6.0 * zoom;
    let bar_x = p4.x + one_dir * 4.0 * zoom;
    painter.line_segment(
        [Pos2::new(bar_x, p4.y - bar), Pos2::new(bar_x, p4.y + bar)],
        stroke,
    );
    painter.text(
        Pos2::new(p4.x + one_dir * 7.0 * zoom, p4.y - 8.0 * zoom),
        Align2::CENTER_CENTER,
        "1",
        theme::semi((10.0 * zoom).clamp(7.0, 13.0)),
        stroke.color,
    );
}

fn fit_diagram_view(session: &mut Session) {
    let Some(model) = session.model.as_ref() else {
        session.pan = Vec2::new(16.0, 16.0);
        session.zoom = 1.0;
        return;
    };
    if model.tables.is_empty() {
        session.pan = Vec2::new(16.0, 16.0);
        session.zoom = 1.0;
        return;
    }
    let min_x = model
        .tables
        .iter()
        .map(|t| t.x)
        .fold(f32::INFINITY, f32::min);
    let min_y = model
        .tables
        .iter()
        .map(|t| t.y)
        .fold(f32::INFINITY, f32::min);
    let max_x = model
        .tables
        .iter()
        .map(|t| t.x + t.w)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = model
        .tables
        .iter()
        .map(|t| t.y + t.h)
        .fold(f32::NEG_INFINITY, f32::max);
    let content_w = (max_x - min_x).max(1.0);
    let content_h = (max_y - min_y).max(1.0);
    let pad = 24.0;
    let avail_w = (session.last_canvas_size.x - pad * 2.0).max(120.0);
    let avail_h = (session.last_canvas_size.y - pad * 2.0).max(120.0);
    let zoom = (avail_w / content_w)
        .min(avail_h / content_h)
        .clamp(0.35, 1.25);
    session.zoom = zoom;
    session.target_zoom = zoom;
    session.pan = Vec2::new(
        (session.last_canvas_size.x - content_w * zoom) * 0.5 - min_x * zoom,
        (session.last_canvas_size.y - content_h * zoom) * 0.5 - min_y * zoom,
    );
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

    #[test]
    fn layouts_and_detail_modes_produce_valid_bounds_and_png() {
        let columns = set(
            &["table_name", "column_name", "data_type", "column_key"],
            vec![
                vec!["users", "id", "int", "PK"],
                vec!["users", "email", "text", ""],
                vec!["orders", "id", "int", "PK"],
                vec!["orders", "user_id", "int", ""],
                vec!["items", "id", "int", "PK"],
                vec!["items", "order_id", "int", ""],
            ],
        );
        let mut model = tables_from_result(Some(&columns));
        let fks = set(
            &[
                "table_name",
                "column_name",
                "foreign_table",
                "foreign_column",
            ],
            vec![
                vec!["orders", "user_id", "users", "id"],
                vec!["items", "order_id", "orders", "id"],
            ],
        );
        apply_fks(&mut model, Some(&fks));
        for kind in LayoutKind::ALL {
            for detail in DetailMode::ALL {
                model.detail = detail;
                apply_layout(&mut model, kind);
                assert!(model.width > 0.0 && model.height > 0.0);
                let png = render_png(&model);
                assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            }
        }
    }
}
