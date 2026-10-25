//! Streaming CSV reader.
//!
//! Rows are pulled in batches from a `BufReader<File>`. The file is not loaded
//! whole, and a preview can stop after [`super::import_plan::IMPORT_PREVIEW_ROWS`].

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use csv::StringRecord;

use crate::import_plan::{sanitize_ident, CsvOptions};
use crate::{Error, Result};

/// A CSV file opened for batched reads.
pub struct CsvReader {
    reader: csv::Reader<LossyUtf8<BufReader<File>>>,
    raw_columns: Vec<String>,
    sanitized_columns: Vec<String>,
    options: CsvOptions,
    rows_read: u64,
    lossy: bool,
    pending: Option<StringRecord>,
    finished: bool,
}

impl CsvReader {
    pub fn open(path: &Path, options: &CsvOptions) -> Result<Self> {
        let delimiter = match options.delimiter {
            Some(delimiter) => delimiter,
            None => sniff_delimiter(path)?,
        };
        let file = File::open(path)?;
        let reader = csv::ReaderBuilder::new()
            .delimiter(delimiter)
            .has_headers(false)
            .flexible(true)
            .from_reader(LossyUtf8::new(BufReader::new(file)));

        let mut opened = Self {
            reader,
            raw_columns: Vec::new(),
            sanitized_columns: Vec::new(),
            options: options.clone(),
            rows_read: 0,
            lossy: false,
            pending: None,
            finished: false,
        };
        opened.read_header()?;
        Ok(opened)
    }

    pub fn raw_columns(&self) -> &[String] {
        &self.raw_columns
    }

    pub fn sanitized_columns(&self) -> &[String] {
        &self.sanitized_columns
    }

    pub fn rows_read(&self) -> u64 {
        self.rows_read
    }

    pub fn lossy_warning(&self) -> Option<String> {
        if self.lossy {
            Some("File is not valid UTF-8; invalid bytes were replaced.".to_string())
        } else {
            None
        }
    }

    /// Next `limit` data rows. An empty vec means end of file.
    pub fn next_batch(&mut self, limit: usize) -> Result<Vec<Vec<Option<String>>>> {
        if self.finished || limit == 0 {
            return Ok(Vec::new());
        }
        let mut rows = Vec::new();
        while rows.len() < limit {
            let Some(record) = self.pull_record()? else {
                self.finished = true;
                break;
            };
            if let Some(row) = self.finish_record(record) {
                rows.push(row);
                self.rows_read += 1;
            }
        }
        self.lossy = self.reader.get_ref().lossy;
        Ok(rows)
    }

    fn read_header(&mut self) -> Result<()> {
        if self.options.has_header {
            let Some(record) = self.pull_record()? else {
                return Err(Error::msg("CSV file has no rows"));
            };
            let fields = record_fields(&record);
            if fields.iter().all(|field| field.is_empty()) {
                return Err(Error::msg("CSV file has no columns"));
            }
            let (raw, sanitized) = name_columns(&fields);
            self.raw_columns = raw;
            self.sanitized_columns = sanitized;
        } else {
            let Some(record) = self.pull_record()? else {
                return Err(Error::msg("CSV file has no rows"));
            };
            let width = record.len().max(1);
            let fields: Vec<String> = (1..=width).map(|index| format!("col_{index}")).collect();
            self.raw_columns = fields.clone();
            self.sanitized_columns = fields;
            self.pending = Some(record);
        }
        self.lossy = self.reader.get_ref().lossy;
        if self.raw_columns.is_empty() {
            return Err(Error::msg("CSV file has no columns"));
        }
        Ok(())
    }

    fn pull_record(&mut self) -> Result<Option<StringRecord>> {
        if let Some(record) = self.pending.take() {
            return Ok(Some(record));
        }
        let mut record = StringRecord::new();
        match self.reader.read_record(&mut record) {
            Ok(true) => Ok(Some(record)),
            Ok(false) => Ok(None),
            Err(err) => Err(csv_error(err)),
        }
    }

    fn finish_record(&self, record: StringRecord) -> Option<Vec<Option<String>>> {
        let width = self.raw_columns.len();
        let mut row = Vec::with_capacity(width);
        let mut any = false;
        for index in 0..width {
            let field = record.get(index).unwrap_or("");
            let cell = normalize_cell(field, &self.options);
            if cell.as_ref().is_some_and(|text| !text.is_empty())
                || cell.is_none() && !field.is_empty()
            {
                any = true;
            }
            if cell.as_ref().is_some_and(|text| !text.is_empty()) {
                any = true;
            }
            row.push(cell);
        }
        // A fully empty physical line is not a row. A row of empty fields that
        // became NULL still counts when empty-as-NULL is on and the line had
        // delimiters (more than one field) or a quoted empty field.
        let fields_present = record.len();
        if !any && fields_present <= 1 && record.iter().all(|field| field.trim().is_empty()) {
            return None;
        }
        if !any && !self.options.empty_as_null {
            return None;
        }
        Some(row)
    }
}

fn normalize_cell(field: &str, options: &CsvOptions) -> Option<String> {
    let text = if options.trim {
        field.trim().to_string()
    } else {
        field.to_string()
    };
    if text.is_empty() && options.empty_as_null {
        None
    } else {
        Some(text)
    }
}

fn name_columns(fields: &[String]) -> (Vec<String>, Vec<String>) {
    let mut used = Vec::new();
    let mut raw = Vec::new();
    let mut sanitized = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let trimmed = field.trim();
        let raw_name = if trimmed.is_empty() {
            format!("col_{}", index + 1)
        } else {
            trimmed.to_string()
        };
        let clean = sanitize_ident(&raw_name, index + 1, &used);
        used.push(clean.clone());
        raw.push(raw_name);
        sanitized.push(clean);
    }
    (raw, sanitized)
}

fn record_fields(record: &StringRecord) -> Vec<String> {
    record.iter().map(|field| field.to_string()).collect()
}

fn csv_error(err: csv::Error) -> Error {
    let message = err.to_string();
    if message.to_ascii_lowercase().contains("quote") {
        Error::msg(format!("A quoted field was not closed ({message})"))
    } else {
        Error::msg(message)
    }
}

fn sniff_delimiter(path: &Path) -> Result<u8> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; 8192];
    let n = file.read(&mut buf)?;
    buf.truncate(n);
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if text.starts_with('\u{feff}') {
        text = text.trim_start_matches('\u{feff}').to_string();
    }
    Ok(crate::detect_delimiter(&text))
}

/// Decode invalid UTF-8 as U+FFFD without loading the file.
struct LossyUtf8<R> {
    inner: R,
    pending: Vec<u8>,
    decoded: Vec<u8>,
    pos: usize,
    lossy: bool,
    eof: bool,
    bom_pending: bool,
}

impl<R: Read> LossyUtf8<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            pending: Vec::new(),
            decoded: Vec::new(),
            pos: 0,
            lossy: false,
            eof: false,
            bom_pending: true,
        }
    }

    fn strip_bom(&mut self) {
        if !self.bom_pending || self.decoded.is_empty() {
            return;
        }
        const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
        if self.decoded.len() >= BOM.len() {
            self.bom_pending = false;
            if self.decoded.starts_with(BOM) {
                self.decoded.drain(..BOM.len());
            }
        }
    }

    fn absorb(&mut self, input: &[u8]) {
        self.pending.extend_from_slice(input);
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(text) => {
                    self.decoded.extend_from_slice(text.as_bytes());
                    self.pending.clear();
                    break;
                }
                Err(err) => {
                    let valid = err.valid_up_to();
                    self.decoded.extend_from_slice(&self.pending[..valid]);
                    match err.error_len() {
                        Some(len) => {
                            self.decoded.extend_from_slice("\u{FFFD}".as_bytes());
                            self.pending.drain(..valid + len);
                            self.lossy = true;
                        }
                        None => {
                            self.pending.drain(..valid);
                            break;
                        }
                    }
                }
            }
        }
    }
}

impl<R: Read> Read for LossyUtf8<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            self.strip_bom();
            if self.pos < self.decoded.len() {
                let n = (self.decoded.len() - self.pos).min(buf.len());
                buf[..n].copy_from_slice(&self.decoded[self.pos..self.pos + n]);
                self.pos += n;
                if self.pos == self.decoded.len() {
                    self.pos = 0;
                    self.decoded.clear();
                }
                return Ok(n);
            }
            if self.eof {
                if self.pending.is_empty() {
                    return Ok(0);
                }
                self.decoded.extend_from_slice("\u{FFFD}".as_bytes());
                self.pending.clear();
                self.lossy = true;
                continue;
            }
            let mut tmp = [0u8; 8192];
            let n = self.inner.read(&mut tmp)?;
            if n == 0 {
                self.eof = true;
                continue;
            }
            self.absorb(&tmp[..n]);
        }
    }
}

/// Parse an in-memory document with the same reader rules as a file.
pub fn parse_csv_text(
    source_label: &str,
    text: &str,
    options: &CsvOptions,
    row_cap: Option<usize>,
) -> Result<crate::ParsedSheet> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let delimiter = options
        .delimiter
        .unwrap_or_else(|| crate::detect_delimiter(text));
    let mut builder = csv::ReaderBuilder::new();
    builder
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true);
    let mut reader = builder.from_reader(text.as_bytes());
    let mut records = Vec::new();
    let mut record = StringRecord::new();
    loop {
        match reader.read_record(&mut record) {
            Ok(true) => records.push(record.clone()),
            Ok(false) => break,
            Err(err) => return Err(csv_error(err)),
        }
    }
    if records.is_empty() {
        return Err(Error::msg(format!("{source_label} has no rows")));
    }
    let (header, data) = if options.has_header {
        let fields = record_fields(&records[0]);
        if fields.iter().all(|field| field.trim().is_empty()) {
            return Err(Error::msg(format!("{source_label} has no columns")));
        }
        (fields, &records[1..])
    } else {
        let width = records.iter().map(StringRecord::len).max().unwrap_or(0);
        if width == 0 {
            return Err(Error::msg(format!("{source_label} has no columns")));
        }
        (
            (1..=width).map(|index| format!("col_{index}")).collect(),
            records.as_slice(),
        )
    };
    let (raw, _sanitized) = if options.has_header {
        name_columns(&header)
    } else {
        (header.clone(), header.clone())
    };
    // Preview column names stay sanitized, matching the names used when creating.
    let columns = if options.has_header {
        name_columns(&header).1
    } else {
        raw.clone()
    };
    let mut truncated = false;
    let mut rows = Vec::new();
    for record in data {
        let row_opt = {
            // Reuse finish rules without a CsvReader.
            let width = columns.len();
            let mut row = Vec::with_capacity(width);
            let mut any = false;
            for index in 0..width {
                let field = record.get(index).unwrap_or("");
                let cell = normalize_cell(field, options);
                if cell.as_ref().is_some_and(|text| !text.is_empty()) {
                    any = true;
                }
                row.push(cell);
            }
            if !any && !options.empty_as_null {
                None
            } else if !any
                && record.len() <= 1
                && record.iter().all(|field| field.trim().is_empty())
            {
                None
            } else {
                Some(row)
            }
        };
        let Some(row) = row_opt else {
            continue;
        };
        if row_cap.is_some_and(|cap| rows.len() >= cap) {
            truncated = true;
            break;
        }
        rows.push(row);
    }
    Ok(crate::ParsedSheet {
        source_label: source_label.to_string(),
        columns,
        rows,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_file(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = dir.join(name);
        let mut file = File::create(&path).unwrap();
        file.write_all(bytes).unwrap();
        path
    }

    #[test]
    fn quotes_crlf_and_bom_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"name,note\r\nAda,\"hello, \"\"world\"\"\"\r\nGrace,line\r\n");
        let path = write_file(dir.path(), "people.csv", &bytes);
        let mut reader = CsvReader::open(&path, &CsvOptions::default()).unwrap();
        assert_eq!(reader.raw_columns(), ["name", "note"]);
        let rows = reader.next_batch(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][1].as_deref(), Some("hello, \"world\""));
        assert_eq!(rows[1][0].as_deref(), Some("Grace"));
        assert!(reader.next_batch(10).unwrap().is_empty());
        assert!(!reader.lossy_warning().is_some());
    }

    #[test]
    fn auto_detects_semicolon_and_trims_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_file(dir.path(), "semi.csv", b"name;city\n Ada ; London \n");
        let mut options = CsvOptions::default();
        options.trim = true;
        let mut reader = CsvReader::open(&path, &options).unwrap();
        assert_eq!(reader.raw_columns(), ["name", "city"]);
        let rows = reader.next_batch(10).unwrap();
        assert_eq!(rows[0][0].as_deref(), Some("Ada"));
        assert_eq!(rows[0][1].as_deref(), Some("London"));
    }

    #[test]
    fn empty_as_null_and_inference_flag_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_file(dir.path(), "blank.csv", b"name,qty\nAda,\n,2\n");
        let mut options = CsvOptions::default();
        options.empty_as_null = true;
        let mut reader = CsvReader::open(&path, &options).unwrap();
        let rows = reader.next_batch(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][1], None);
        assert_eq!(rows[1][0], None);
        assert_eq!(rows[1][1].as_deref(), Some("2"));
        assert!(CsvOptions::default().infer_types);
        assert!(!CsvOptions::default().empty_as_null);
    }

    #[test]
    fn lossy_utf8_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = write_file(dir.path(), "bad.csv", b"name\n\xffAda\n");
        let mut reader = CsvReader::open(&path, &CsvOptions::default()).unwrap();
        let rows = reader.next_batch(10).unwrap();
        assert_eq!(rows.len(), 1);
        assert!(rows[0][0].as_deref().unwrap().contains('\u{FFFD}'));
        assert!(reader.lossy_warning().is_some());
    }

    #[test]
    fn streams_without_a_row_cap() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.csv");
        let mut file = File::create(&path).unwrap();
        writeln!(file, "n").unwrap();
        for n in 0..250 {
            writeln!(file, "{n}").unwrap();
        }
        drop(file);
        let mut reader = CsvReader::open(&path, &CsvOptions::default()).unwrap();
        let mut total = 0;
        loop {
            let batch = reader.next_batch(40).unwrap();
            if batch.is_empty() {
                break;
            }
            total += batch.len();
        }
        assert_eq!(total, 250);
        assert_eq!(reader.rows_read(), 250);
    }
}
