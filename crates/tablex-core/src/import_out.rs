//! File destinations and saved import jobs.
//!
//! A file target writes one file per source as the rows stream in. The job
//! document is the JSON stored in `~/.config/tablex/jobs/*.tablex-import`.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::EngineKind;
use crate::import_plan::{insert_sql, text_fallback, ColumnMapEntry, ImportAction, SourceRef};
use crate::result::CellValue;
use crate::{Error, Result, SourceKind};

/// Formats a file target can create.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputFormat {
    Csv,
    JsonLines,
    Json,
    SqlInsert,
    Excel,
}

impl OutputFormat {
    pub fn all() -> [Self; 5] {
        [
            Self::Csv,
            Self::JsonLines,
            Self::Json,
            Self::SqlInsert,
            Self::Excel,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Csv => "CSV files",
            Self::JsonLines => "JSON lines",
            Self::Json => "JSON files",
            Self::SqlInsert => "SQL INSERT",
            Self::Excel => "Excel files",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::JsonLines => "jsonl",
            Self::Json => "json",
            Self::SqlInsert => "sql",
            Self::Excel => "xlsx",
        }
    }
}

/// `{label}.{ext}`, with characters a file name cannot keep turned into `_`.
pub fn default_output_name(label: &str, format: OutputFormat) -> String {
    let mut safe = String::new();
    for ch in label.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            safe.push(ch);
        } else if !safe.is_empty() && !safe.ends_with('_') {
            safe.push('_');
        }
    }
    while safe.ends_with('_') {
        safe.pop();
    }
    if safe.is_empty() {
        safe = "import".into();
    }
    format!("{safe}.{}", format.extension())
}

/// The file name that will be created for one source. Keeps an extension the
/// user already typed when it matches the format.
pub fn output_file_name(target: &str, format: OutputFormat) -> String {
    let trimmed = target.trim();
    let base = Path::new(trimmed)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .filter(|name| !name.is_empty() && name != "." && name != "..")
        .unwrap_or_else(|| "import".into());
    let mut clean = String::new();
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
            clean.push(ch);
        } else if !clean.is_empty() && !clean.ends_with('_') {
            clean.push('_');
        }
    }
    while clean.ends_with('_') || clean.ends_with('.') {
        clean.pop();
    }
    if clean.is_empty() {
        clean = "import".into();
    }
    let ext = format.extension();
    if clean
        .rsplit_once('.')
        .is_some_and(|(_, found)| found.eq_ignore_ascii_case(ext))
    {
        clean
    } else if clean.contains('.') {
        let stem = clean.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(&clean);
        format!("{stem}.{ext}")
    } else {
        format!("{clean}.{ext}")
    }
}

/// Streams one output file. Call [`FileSink::finish`] so JSON arrays and Excel close.
pub struct FileSink {
    format: OutputFormat,
    columns: Vec<String>,
    sql_engine: EngineKind,
    sql_table: String,
    csv: Option<csv::Writer<BufWriter<File>>>,
    text: Option<BufWriter<File>>,
    json_started: bool,
    /// Excel workbooks are assembled on finish. rust_xlsxwriter keeps the sheet
    /// in memory until save, so rows are held here instead of a half-open book.
    excel_rows: Option<Vec<Vec<String>>>,
    path: PathBuf,
}

impl FileSink {
    pub fn create(
        directory: &Path,
        file_name: &str,
        format: OutputFormat,
        columns: &[String],
        sql_engine: EngineKind,
    ) -> Result<Self> {
        std::fs::create_dir_all(directory)?;
        let path = directory.join(file_name);
        let sql_table = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .filter(|stem| !stem.is_empty())
            .unwrap_or_else(|| "import".into());
        let mut sink = Self {
            format,
            columns: columns.to_vec(),
            sql_engine,
            sql_table,
            csv: None,
            text: None,
            json_started: false,
            excel_rows: None,
            path: path.clone(),
        };
        match format {
            OutputFormat::Csv => {
                let file = File::create(&path)?;
                let mut writer = csv::WriterBuilder::new().from_writer(BufWriter::new(file));
                writer
                    .write_record(columns)
                    .map_err(|err| Error::msg(err.to_string()))?;
                sink.csv = Some(writer);
            }
            OutputFormat::JsonLines | OutputFormat::SqlInsert => {
                sink.text = Some(BufWriter::new(File::create(&path)?));
            }
            OutputFormat::Json => {
                let mut writer = BufWriter::new(File::create(&path)?);
                writer.write_all(b"[\n")?;
                sink.text = Some(writer);
            }
            OutputFormat::Excel => {
                sink.excel_rows = Some(vec![columns.to_vec()]);
            }
        }
        Ok(sink)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write_batch(&mut self, rows: &[Vec<Option<String>>]) -> Result<()> {
        for row in rows {
            self.write_one(row)?;
        }
        Ok(())
    }

    fn write_one(&mut self, row: &[Option<String>]) -> Result<()> {
        match self.format {
            OutputFormat::Csv => {
                let writer = self
                    .csv
                    .as_mut()
                    .ok_or_else(|| Error::msg("CSV writer is closed"))?;
                let fields = (0..self.columns.len())
                    .map(|index| row.get(index).and_then(|cell| cell.clone()).unwrap_or_default());
                writer
                    .write_record(fields)
                    .map_err(|err| Error::msg(err.to_string()))?;
            }
            OutputFormat::JsonLines => {
                let writer = self
                    .text
                    .as_mut()
                    .ok_or_else(|| Error::msg("JSON writer is closed"))?;
                serde_json::to_writer(&mut *writer, &json_object(&self.columns, row))
                    .map_err(|err| Error::msg(err.to_string()))?;
                writer.write_all(b"\n")?;
            }
            OutputFormat::Json => {
                let writer = self
                    .text
                    .as_mut()
                    .ok_or_else(|| Error::msg("JSON writer is closed"))?;
                if self.json_started {
                    writer.write_all(b",\n")?;
                }
                self.json_started = true;
                serde_json::to_writer(&mut *writer, &json_object(&self.columns, row))
                    .map_err(|err| Error::msg(err.to_string()))?;
            }
            OutputFormat::SqlInsert => {
                let types = vec![text_fallback(self.sql_engine).to_string(); self.columns.len()];
                let statement = insert_sql(
                    self.sql_engine,
                    "",
                    &self.sql_table,
                    &self.columns,
                    &types,
                    std::slice::from_ref(&row.to_vec()),
                )?;
                let writer = self
                    .text
                    .as_mut()
                    .ok_or_else(|| Error::msg("SQL writer is closed"))?;
                writeln!(writer, "{statement};")?;
            }
            OutputFormat::Excel => {
                let stored = self
                    .excel_rows
                    .as_mut()
                    .ok_or_else(|| Error::msg("Excel writer is closed"))?;
                stored.push(
                    (0..self.columns.len())
                        .map(|index| {
                            row.get(index)
                                .and_then(|cell| cell.clone())
                                .unwrap_or_default()
                        })
                        .collect(),
                );
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<PathBuf> {
        match self.format {
            OutputFormat::Csv => {
                if let Some(writer) = self.csv.as_mut() {
                    writer.flush().map_err(|err| Error::msg(err.to_string()))?;
                }
            }
            OutputFormat::Json => {
                if let Some(writer) = self.text.as_mut() {
                    writer.write_all(b"\n]\n")?;
                    writer.flush()?;
                }
            }
            OutputFormat::JsonLines | OutputFormat::SqlInsert => {
                if let Some(writer) = self.text.as_mut() {
                    writer.flush()?;
                }
            }
            OutputFormat::Excel => {
                let rows = self.excel_rows.take().unwrap_or_default();
                let mut book = rust_xlsxwriter::Workbook::new();
                let sheet = book
                    .add_worksheet()
                    .set_name("data")
                    .map_err(|err| Error::msg(err.to_string()))?;
                for (row_index, row) in rows.iter().enumerate() {
                    for (column, cell) in row.iter().enumerate() {
                        sheet
                            .write_string(row_index as u32, column as u16, cell)
                            .map_err(|err| Error::msg(err.to_string()))?;
                    }
                }
                book.save(&self.path)
                    .map_err(|err| Error::msg(err.to_string()))?;
            }
        }
        Ok(self.path)
    }
}

pub fn excel_export(columns: &[String], rows: &[Vec<CellValue>]) -> Result<Vec<u8>> {
    excel_export_sheets(&[("data", columns, rows)])
}

pub fn excel_export_sheets(sheets: &[(&str, &[String], &[Vec<CellValue>])]) -> Result<Vec<u8>> {
    let mut book = rust_xlsxwriter::Workbook::new();
    let mut used_names = std::collections::HashSet::new();
    for (sheet_idx, (raw_name, columns, rows)) in sheets.iter().enumerate() {
        let mut clean: String = raw_name
            .chars()
            .map(|c| {
                if matches!(c, '\\' | '/' | ':' | '*' | '?' | '[' | ']') {
                    '_'
                } else {
                    c
                }
            })
            .take(31)
            .collect();
        if clean.is_empty() {
            clean = format!("Sheet{}", sheet_idx + 1);
        }
        if !used_names.insert(clean.to_ascii_lowercase()) {
            let suffix = format!("_{}", sheet_idx + 1);
            let stem: String = clean.chars().take(31 - suffix.len()).collect();
            clean = format!("{stem}{suffix}");
            used_names.insert(clean.to_ascii_lowercase());
        }
        let sheet = book
            .add_worksheet()
            .set_name(&clean)
            .map_err(|err| Error::msg(err.to_string()))?;
        for (col_idx, name) in columns.iter().enumerate() {
            sheet
                .write_string(0, col_idx as u16, name)
                .map_err(|err| Error::msg(err.to_string()))?;
        }
        for (row_idx, row) in rows.iter().enumerate() {
            let r = (row_idx + 1) as u32;
            for (col_idx, cell) in row.iter().enumerate() {
                if col_idx >= columns.len() {
                    continue;
                }
                let c = col_idx as u16;
                match cell {
                    CellValue::Text(text) => {
                        let trimmed = text.trim();
                        if let Ok(num) = trimmed.parse::<f64>() {
                            if !trimmed.starts_with('0')
                                || trimmed.len() == 1
                                || trimmed.starts_with("0.")
                            {
                                sheet
                                    .write_number(r, c, num)
                                    .map_err(|err| Error::msg(err.to_string()))?;
                                continue;
                            }
                        }
                        sheet
                            .write_string(r, c, text)
                            .map_err(|err| Error::msg(err.to_string()))?;
                    }
                    CellValue::Null => {}
                }
            }
        }
    }
    book.save_to_buffer().map_err(|err| Error::msg(err.to_string()))
}

fn json_object(columns: &[String], row: &[Option<String>]) -> serde_json::Map<String, serde_json::Value> {
    let mut map = serde_json::Map::new();
    for (index, column) in columns.iter().enumerate() {
        let value = match row.get(index) {
            Some(Some(text)) => serde_json::Value::String(text.clone()),
            _ => serde_json::Value::Null,
        };
        map.insert(column.clone(), value);
    }
    map
}

/// Where a saved job sends its rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SavedTarget {
    Database {
        connection_id: Option<uuid::Uuid>,
        schema: String,
    },
    Files {
        format: OutputFormat,
        directory: String,
    },
}

/// One source row, without the preview sample. Run reads `origin` again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedImportSource {
    pub label: String,
    pub target_table: String,
    pub action: ImportAction,
    pub included: bool,
    pub origin: SourceRef,
    pub columns: Vec<String>,
    pub column_map: Option<Vec<ColumnMapEntry>>,
}

/// JSON document written to `*.tablex-import`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportJobDocument {
    pub version: u32,
    pub source_kind: SourceKind,
    pub delimiter: Option<u8>,
    pub has_header: bool,
    pub empty_as_null: bool,
    pub trim_fields: bool,
    pub infer_types: bool,
    pub rollback_on_error: bool,
    pub json_root: String,
    pub excel_skip_rows: u32,
    pub xml_item: String,
    pub target: SavedTarget,
    pub sources: Vec<SavedImportSource>,
}

pub const IMPORT_JOB_VERSION: u32 = 1;

/// `~/.config/tablex/jobs`, or `$XDG_CONFIG_HOME/tablex/jobs` when that is set.
pub fn import_jobs_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("tablex").join("jobs")
}

pub fn save_import_job(path: &Path, document: &ImportJobDocument) -> Result<()> {
    if document.version != IMPORT_JOB_VERSION {
        return Err(Error::msg(format!(
            "Import job version {} is not supported",
            document.version
        )));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let text = serde_json::to_string_pretty(document)
        .map_err(|err| Error::msg(format!("Could not save the import job: {err}")))?;
    std::fs::write(path, text)?;
    Ok(())
}

pub fn load_import_job(path: &Path) -> Result<ImportJobDocument> {
    let text = std::fs::read_to_string(path)?;
    let document: ImportJobDocument = serde_json::from_str(&text)
        .map_err(|err| Error::msg(format!("Could not open the import job: {err}")))?;
    if document.version != IMPORT_JOB_VERSION {
        return Err(Error::msg(format!(
            "Import job version {} is not supported",
            document.version
        )));
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import_csv::CsvReader;
    use crate::import_plan::CsvOptions;

    #[test]
    fn csv_sink_round_trips_and_job_document_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = FileSink::create(
            dir.path(),
            "people.csv",
            OutputFormat::Csv,
            &["name".into(), "city".into()],
            EngineKind::Postgres,
        )
        .unwrap();
        sink.write_batch(&[
            vec![Some("Ada".into()), Some("London".into())],
            vec![Some("Grace".into()), None],
        ])
        .unwrap();
        let path = sink.finish().unwrap();
        let mut reader = CsvReader::open(&path, &CsvOptions::default()).unwrap();
        let rows = reader.next_batch(10).unwrap();
        assert_eq!(reader.raw_columns(), ["name", "city"]);
        assert_eq!(rows[1][0].as_deref(), Some("Grace"));
        assert!(rows[1][1].as_deref().unwrap_or("").is_empty());

        let document = ImportJobDocument {
            version: IMPORT_JOB_VERSION,
            source_kind: SourceKind::JsonLines,
            delimiter: None,
            has_header: true,
            empty_as_null: false,
            trim_fields: false,
            infer_types: true,
            rollback_on_error: true,
            json_root: String::new(),
            excel_skip_rows: 0,
            xml_item: "row".into(),
            target: SavedTarget::Files {
                format: OutputFormat::Csv,
                directory: dir.path().display().to_string(),
            },
            sources: vec![SavedImportSource {
                label: "people".into(),
                target_table: "people.csv".into(),
                action: ImportAction::CreateOrAppend,
                included: true,
                origin: SourceRef::JsonLines {
                    path: "/tmp/people.jsonl".into(),
                },
                columns: vec!["name".into(), "city".into()],
                column_map: Some(vec![ColumnMapEntry {
                    source: "name".into(),
                    target: "name".into(),
                    include: true,
                }]),
            }],
        };
        let saved = dir.path().join("job.tablex-import");
        save_import_job(&saved, &document).unwrap();
        let loaded = load_import_job(&saved).unwrap();
        assert_eq!(loaded, document);
        assert_eq!(
            default_output_name("People · Q1", OutputFormat::Excel),
            "People_Q1.xlsx"
        );
    }

    #[test]
    fn sql_and_json_sinks_write_every_row() {
        let dir = tempfile::tempdir().unwrap();
        let mut sink = FileSink::create(
            dir.path(),
            "people.sql",
            OutputFormat::SqlInsert,
            &["name".into()],
            EngineKind::Postgres,
        )
        .unwrap();
        sink.write_batch(&[vec![Some("Ada".into())], vec![Some("O'Hara".into())]])
            .unwrap();
        let path = sink.finish().unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains("INSERT INTO \"people\""));
        assert!(text.contains("'O''Hara'"));

        let mut sink = FileSink::create(
            dir.path(),
            "people.json",
            OutputFormat::Json,
            &["name".into()],
            EngineKind::Postgres,
        )
        .unwrap();
        sink.write_batch(&[vec![Some("Ada".into())], vec![None]]).unwrap();
        let path = sink.finish().unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value.as_array().unwrap().len(), 2);
        assert!(value[1]["name"].is_null());
    }

    #[test]
    fn test_excel_export_bytes() {
        let cols = vec!["name".to_string(), "age".to_string(), "zip".to_string()];
        let rows = vec![
            vec![
                CellValue::Text("Alice".into()),
                CellValue::Text("30".into()),
                CellValue::Text("01234".into()),
            ],
            vec![
                CellValue::Text("Bob".into()),
                CellValue::Null,
                CellValue::Text("90210".into()),
            ],
        ];
        let bytes = excel_export(&cols, &rows).unwrap();
        assert!(bytes.starts_with(b"PK\x03\x04"));
        assert!(bytes.len() > 100);
    }
}
