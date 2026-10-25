//! Streaming readers for JSON lines, JSON arrays, Excel sheets, and XML items.
//!
//! JSON and XML freeze their column list from the first [`IMPORT_INFER_ROWS`]
//! records, then keep streaming. Excel loads one sheet (calamine's model) and
//! still yields every data row with no extra cap.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use calamine::Reader;
use serde_json::Value;

use crate::import_csv::CsvReader;
use crate::import_plan::{sanitize_ident, CsvOptions, SourceRef, IMPORT_INFER_ROWS, IMPORT_PREVIEW_ROWS};
use crate::{Error, ParsedSheet, Result};

/// A file source opened for batched reads.
pub enum FileCursor {
    Csv(CsvReader),
    Records(RecordCursor),
    Excel(ExcelCursor),
}

impl FileCursor {
    pub fn open(source: &SourceRef, csv: &CsvOptions) -> Result<Self> {
        match source {
            SourceRef::Csv { path } => Ok(Self::Csv(CsvReader::open(Path::new(path), csv)?)),
            SourceRef::JsonLines { path } => {
                Ok(Self::Records(RecordCursor::json_lines(Path::new(path))?))
            }
            SourceRef::Json { path, root } => Ok(Self::Records(RecordCursor::json_array(
                Path::new(path),
                root,
            )?)),
            SourceRef::Excel {
                path,
                sheet,
                skip_rows,
            } => Ok(Self::Excel(ExcelCursor::open(
                Path::new(path),
                sheet,
                *skip_rows,
            )?)),
            SourceRef::Xml { path, item } => {
                Ok(Self::Records(RecordCursor::xml_items(Path::new(path), item)?))
            }
            SourceRef::Table { .. } | SourceRef::Query { .. } => {
                Err(Error::msg("That source is not a file"))
            }
        }
    }

    pub fn columns(&self) -> &[String] {
        match self {
            Self::Csv(reader) => reader.raw_columns(),
            Self::Records(reader) => reader.columns(),
            Self::Excel(reader) => reader.columns(),
        }
    }

    pub fn next_batch(&mut self, limit: usize) -> Result<Vec<Vec<Option<String>>>> {
        match self {
            Self::Csv(reader) => reader.next_batch(limit),
            Self::Records(reader) => reader.next_batch(limit),
            Self::Excel(reader) => reader.next_batch(limit),
        }
    }

    pub fn warning(&self) -> Option<String> {
        match self {
            Self::Csv(reader) => reader.lossy_warning(),
            Self::Records(_) | Self::Excel(_) => None,
        }
    }
}

/// Sheet names in workbook order.
pub fn excel_sheet_names(path: &Path) -> Result<Vec<String>> {
    let workbook = calamine::open_workbook_auto(path)
        .map_err(|err| Error::msg(format!("Could not open the workbook: {err}")))?;
    let names = workbook.sheet_names();
    if names.is_empty() {
        return Err(Error::msg(format!(
            "{} has no sheets",
            path.display()
        )));
    }
    Ok(names)
}

/// First [`IMPORT_PREVIEW_ROWS`] of any file source.
pub fn preview_source(source: &SourceRef, csv: &CsvOptions) -> Result<ParsedSheet> {
    let label = source_label(source);
    let mut cursor = FileCursor::open(source, csv)?;
    if cursor.columns().is_empty() {
        return Err(Error::msg(format!("{label} has no columns")));
    }
    let columns = cursor.columns().to_vec();
    let mut rows = Vec::new();
    while rows.len() < IMPORT_PREVIEW_ROWS {
        let batch = cursor.next_batch(IMPORT_PREVIEW_ROWS - rows.len())?;
        if batch.is_empty() {
            break;
        }
        rows.extend(batch);
    }
    let truncated = rows.len() >= IMPORT_PREVIEW_ROWS && !cursor.next_batch(1)?.is_empty();
    Ok(ParsedSheet {
        source_label: label,
        columns,
        rows,
        truncated,
    })
}

fn source_label(source: &SourceRef) -> String {
    match source {
        SourceRef::Excel { path, sheet, .. } => {
            format!("{} · {sheet}", file_stem(Path::new(path)))
        }
        SourceRef::Csv { path }
        | SourceRef::JsonLines { path }
        | SourceRef::Json { path, .. }
        | SourceRef::Xml { path, .. } => file_stem(Path::new(path)),
        SourceRef::Table { name, .. } => name.clone(),
        SourceRef::Query { .. } => "query".to_string(),
    }
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "import".to_string())
}

/// JSON lines, a JSON array, or XML items, with columns frozen from the sample.
pub struct RecordCursor {
    columns: Vec<String>,
    pending: VecDeque<Vec<Option<String>>>,
    incoming: RecordIncoming,
    row_number: u64,
    sealed: bool,
    sample: usize,
}

enum RecordIncoming {
    Lines(BufReader<File>),
    Array(JsonArray),
    Xml(XmlItems),
}

impl RecordCursor {
    pub fn json_lines(path: &Path) -> Result<Self> {
        let file = File::open(path)?;
        let mut cursor = Self::new(RecordIncoming::Lines(BufReader::new(file)), IMPORT_INFER_ROWS);
        cursor.preload()?;
        Ok(cursor)
    }

    pub fn json_array(path: &Path, root: &str) -> Result<Self> {
        let array = JsonArray::open(path, root)?;
        let mut cursor = Self::new(RecordIncoming::Array(array), IMPORT_INFER_ROWS);
        cursor.preload()?;
        Ok(cursor)
    }

    pub fn xml_items(path: &Path, item: &str) -> Result<Self> {
        let xml = XmlItems::open(path, item)?;
        let mut cursor = Self::new(RecordIncoming::Xml(xml), IMPORT_INFER_ROWS);
        cursor.preload()?;
        Ok(cursor)
    }

    fn new(incoming: RecordIncoming, sample: usize) -> Self {
        Self {
            columns: Vec::new(),
            pending: VecDeque::new(),
            incoming,
            row_number: 0,
            sealed: false,
            sample: sample.max(1),
        }
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn next_batch(&mut self, limit: usize) -> Result<Vec<Vec<Option<String>>>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut rows = Vec::new();
        while rows.len() < limit {
            if let Some(row) = self.pending.pop_front() {
                rows.push(row);
                continue;
            }
            if !self.pull_one()? {
                break;
            }
        }
        Ok(rows)
    }

    fn preload(&mut self) -> Result<()> {
        let mut sample = Vec::new();
        while sample.len() < self.sample {
            self.row_number = sample.len() as u64;
            match self.next_fields()? {
                None => break,
                Some(fields) => {
                    for (key, _) in &fields {
                        if !self.columns.iter().any(|column| column == key) {
                            self.columns.push(key.clone());
                        }
                    }
                    sample.push(fields);
                }
            }
        }
        self.sealed = true;
        self.row_number = sample.len() as u64;
        if self.columns.is_empty() {
            return Err(Error::msg("The file has no columns"));
        }
        for fields in &sample {
            self.pending.push_back(self.align(fields));
        }
        Ok(())
    }

    fn pull_one(&mut self) -> Result<bool> {
        let Some(fields) = self.next_fields()? else {
            return Ok(false);
        };
        self.row_number += 1;
        self.pending.push_back(self.align(&fields));
        Ok(true)
    }

    fn align(&self, fields: &[(String, Option<String>)]) -> Vec<Option<String>> {
        self.columns
            .iter()
            .map(|column| {
                fields
                    .iter()
                    .find(|(key, _)| key == column)
                    .and_then(|(_, value)| value.clone())
            })
            .collect()
    }

    fn next_fields(&mut self) -> Result<Option<Vec<(String, Option<String>)>>> {
        match &mut self.incoming {
            RecordIncoming::Lines(reader) => next_jsonl(reader, self.row_number + 1),
            RecordIncoming::Array(array) => {
                let value = array.next_value()?;
                match value {
                    None => Ok(None),
                    Some(value) => Ok(Some(object_fields(value, self.row_number + 1)?)),
                }
            }
            RecordIncoming::Xml(xml) => xml.next_item(),
        }
    }
}

fn next_jsonl(
    reader: &mut BufReader<File>,
    row_number: u64,
) -> Result<Option<Vec<(String, Option<String>)>>> {
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line)?;
        if read == 0 {
            return Ok(None);
        }
        if row_number == 1 && line.starts_with('\u{feff}') {
            line = line.trim_start_matches('\u{feff}').to_string();
        }
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line.trim()).map_err(|err| {
            Error::msg(format!("JSON line {row_number} could not be parsed: {err}"))
        })?;
        return Ok(Some(object_fields(value, row_number)?));
    }
}

fn object_fields(value: Value, row_number: u64) -> Result<Vec<(String, Option<String>)>> {
    let Value::Object(map) = value else {
        return Err(Error::msg(format!(
            "Row {row_number} is not a JSON object"
        )));
    };
    Ok(map
        .into_iter()
        .map(|(key, value)| (key, json_cell(value)))
        .collect())
}

fn json_cell(value: Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Number(number) => Some(number.to_string()),
        other => Some(serde_json::to_string(&other).unwrap_or_else(|_| "null".into())),
    }
}

struct JsonArray {
    reader: BufReader<File>,
    buf: Vec<u8>,
    pos: usize,
    eof: bool,
    done: bool,
}

impl JsonArray {
    fn open(path: &Path, root: &str) -> Result<Self> {
        let file = File::open(path)?;
        let mut array = Self {
            reader: BufReader::new(file),
            buf: Vec::new(),
            pos: 0,
            eof: false,
            done: false,
        };
        array.strip_bom()?;
        array.skip_ws()?;
        let root = root.trim();
        if root.is_empty() {
            array.expect(b'[')?;
        } else {
            array.expect(b'{')?;
            array.find_root(root)?;
        }
        Ok(array)
    }

    fn next_value(&mut self) -> Result<Option<Value>> {
        if self.done {
            return Ok(None);
        }
        self.skip_ws()?;
        match self.peek()? {
            None => {
                self.done = true;
                Ok(None)
            }
            Some(b']') => {
                self.pos += 1;
                self.done = true;
                Ok(None)
            }
            Some(b',') => {
                self.pos += 1;
                self.skip_ws()?;
                if self.peek()? == Some(b']') {
                    self.pos += 1;
                    self.done = true;
                    return Ok(None);
                }
                self.read_json()
            }
            Some(_) => self.read_json(),
        }
    }

    fn find_root(&mut self, root: &str) -> Result<()> {
        loop {
            self.skip_ws()?;
            match self.peek()? {
                Some(b'}') | None => {
                    return Err(Error::msg(format!(
                        "Root field \"{root}\" was not found, or it is not an array"
                    )));
                }
                Some(b',') => {
                    self.pos += 1;
                    continue;
                }
                Some(_) => {}
            }
            let key = self.read_key()?;
            self.skip_ws()?;
            self.expect(b':')?;
            self.skip_ws()?;
            if key == root {
                self.expect(b'[')?;
                return Ok(());
            }
            self.skip_value()?;
        }
    }

    fn read_json(&mut self) -> Result<Option<Value>> {
        let end = self.value_end()?;
        let slice = &self.buf[self.pos..end];
        let value = serde_json::from_slice(slice)
            .map_err(|err| Error::msg(format!("Could not parse a JSON value: {err}")))?;
        self.pos = end;
        Ok(Some(value))
    }

    fn read_key(&mut self) -> Result<String> {
        let end = self.value_end()?;
        let slice = &self.buf[self.pos..end];
        let key: String = serde_json::from_slice(slice)
            .map_err(|_| Error::msg("A JSON object key was not a string"))?;
        self.pos = end;
        Ok(key)
    }

    fn skip_value(&mut self) -> Result<()> {
        let end = self.value_end()?;
        self.pos = end;
        Ok(())
    }

    fn value_end(&mut self) -> Result<usize> {
        loop {
            match scan_value(&self.buf, self.pos, self.eof)? {
                Some(end) => return Ok(end),
                None => {
                    if !self.pull()? {
                        return Err(Error::msg("Unexpected end of JSON"));
                    }
                }
            }
        }
    }

    fn expect(&mut self, byte: u8) -> Result<()> {
        self.skip_ws()?;
        match self.peek()? {
            Some(found) if found == byte => {
                self.pos += 1;
                Ok(())
            }
            Some(_) if byte == b'[' && !self.buf.is_empty() => Err(Error::msg(
                "The JSON root field is not an array. Set the root field to the array's key, or leave it empty for a top-level array.",
            )),
            _ => Err(Error::msg(
                "Expected a JSON array. An object needs a root field that names the array.",
            )),
        }
    }

    fn peek(&mut self) -> Result<Option<u8>> {
        self.skip_ws()?;
        if self.pos >= self.buf.len() {
            return Ok(None);
        }
        Ok(Some(self.buf[self.pos]))
    }

    fn skip_ws(&mut self) -> Result<()> {
        loop {
            while self.pos < self.buf.len() && self.buf[self.pos].is_ascii_whitespace() {
                self.pos += 1;
            }
            if self.pos < self.buf.len() || self.eof {
                return Ok(());
            }
            if !self.pull()? {
                return Ok(());
            }
        }
    }

    fn strip_bom(&mut self) -> Result<()> {
        self.pull_at_least(3)?;
        if self.buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
            self.pos = 3;
        }
        Ok(())
    }

    fn pull_at_least(&mut self, needed: usize) -> Result<()> {
        while self.buf.len() < needed && !self.eof {
            if !self.pull()? {
                break;
            }
        }
        Ok(())
    }

    fn pull(&mut self) -> Result<bool> {
        if self.eof {
            return Ok(false);
        }
        if self.pos > 64 * 1024 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        let mut chunk = [0u8; 64 * 1024];
        let read = self.reader.read(&mut chunk)?;
        if read == 0 {
            self.eof = true;
            return Ok(false);
        }
        self.buf.extend_from_slice(&chunk[..read]);
        Ok(true)
    }
}

fn scan_value(buf: &[u8], start: usize, eof: bool) -> Result<Option<usize>> {
    if start >= buf.len() {
        return Ok(None);
    }
    match buf[start] {
        b'"' => scan_string(buf, start),
        b'{' | b'[' => scan_nest(buf, start),
        b't' => scan_literal(buf, start, 4, eof),
        b'f' => scan_literal(buf, start, 5, eof),
        b'n' => scan_literal(buf, start, 4, eof),
        b'-' | b'0'..=b'9' => scan_number(buf, start, eof),
        _ => Err(Error::msg("Unexpected character in JSON")),
    }
}

fn scan_string(buf: &[u8], start: usize) -> Result<Option<usize>> {
    let mut index = start + 1;
    let mut escape = false;
    while index < buf.len() {
        let byte = buf[index];
        if escape {
            escape = false;
        } else if byte == b'\\' {
            escape = true;
        } else if byte == b'"' {
            return Ok(Some(index + 1));
        }
        index += 1;
    }
    Ok(None)
}

fn scan_nest(buf: &[u8], start: usize) -> Result<Option<usize>> {
    let mut depth = 0i32;
    let mut index = start;
    let mut in_string = false;
    let mut escape = false;
    while index < buf.len() {
        let byte = buf[index];
        if in_string {
            if escape {
                escape = false;
            } else if byte == b'\\' {
                escape = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(Some(index + 1));
                }
                if depth < 0 {
                    return Err(Error::msg("Unbalanced JSON"));
                }
            }
            _ => {}
        }
        index += 1;
    }
    Ok(None)
}

fn scan_literal(buf: &[u8], start: usize, len: usize, eof: bool) -> Result<Option<usize>> {
    if buf.len() - start < len {
        return if eof {
            Err(Error::msg("Unexpected end of JSON"))
        } else {
            Ok(None)
        };
    }
    Ok(Some(start + len))
}

fn scan_number(buf: &[u8], start: usize, eof: bool) -> Result<Option<usize>> {
    let mut index = start;
    while index < buf.len() && matches!(buf[index], b'+' | b'-' | b'.' | b'e' | b'E' | b'0'..=b'9')
    {
        index += 1;
    }
    if index == buf.len() && !eof {
        return Ok(None);
    }
    if index == start {
        return Err(Error::msg("Expected a JSON number"));
    }
    Ok(Some(index))
}

struct XmlItems {
    reader: quick_xml::Reader<BufReader<File>>,
    buf: Vec<u8>,
    item: String,
}

impl XmlItems {
    fn open(path: &Path, item: &str) -> Result<Self> {
        let item = item.trim();
        if item.is_empty() {
            return Err(Error::msg("XML needs an item element name"));
        }
        let file = File::open(path)?;
        let mut reader = quick_xml::Reader::from_reader(BufReader::new(file));
        reader.config_mut().trim_text(true);
        Ok(Self {
            reader,
            buf: Vec::new(),
            item: item.to_string(),
        })
    }

    fn next_item(&mut self) -> Result<Option<Vec<(String, Option<String>)>>> {
        use quick_xml::events::Event;
        let item = self.item.clone();
        loop {
            let event = self.read_xml()?;
            match event {
                Event::Start(element) if local_name(element.name().as_ref()) == item => {
                    self.buf.clear();
                    return self.read_item_body();
                }
                Event::Eof => return Ok(None),
                _ => {}
            }
            self.buf.clear();
        }
    }

    fn read_item_body(&mut self) -> Result<Option<Vec<(String, Option<String>)>>> {
        use quick_xml::events::Event;
        let mut fields = Vec::new();
        let mut child: Option<String> = None;
        let mut text = String::new();
        let mut child_depth = 0i32;
        loop {
            let event = self.read_xml()?;
            match event {
                Event::Start(element) => {
                    if child_depth == 0 {
                        child = Some(local_name(element.name().as_ref()));
                        text.clear();
                    }
                    child_depth += 1;
                }
                Event::Empty(element) => {
                    if child_depth == 0 {
                        fields.push((local_name(element.name().as_ref()), None));
                    }
                }
                Event::Text(value) => {
                    if child_depth >= 1 {
                        let piece = value.unescape().map_err(|err| {
                            Error::msg(format!("XML text could not be read: {err}"))
                        })?;
                        if !text.is_empty() && !piece.is_empty() {
                            text.push(' ');
                        }
                        text.push_str(piece.trim());
                    }
                }
                Event::End(_) => {
                    if child_depth > 0 {
                        child_depth -= 1;
                        if child_depth == 0 {
                            if let Some(name) = child.take() {
                                let value = if text.trim().is_empty() {
                                    None
                                } else {
                                    Some(text.trim().to_string())
                                };
                                fields.push((name, value));
                                text.clear();
                            }
                        }
                    } else {
                        self.buf.clear();
                        return Ok(Some(fields));
                    }
                }
                Event::Eof => {
                    return Err(Error::msg("XML item ended before its closing tag"));
                }
                _ => {}
            }
            self.buf.clear();
        }
    }

    fn read_xml(&mut self) -> Result<quick_xml::events::Event<'_>> {
        self.reader
            .read_event_into(&mut self.buf)
            .map_err(|err| Error::msg(format!("XML could not be read: {err}")))
    }
}

fn local_name(qname: &[u8]) -> String {
    let name = std::str::from_utf8(qname).unwrap_or("");
    let local = name.rsplit(':').next().unwrap_or(name);
    local.to_string()
}

/// One worksheet, with `skip_rows` discarded and the next row used as the header.
pub struct ExcelCursor {
    columns: Vec<String>,
    rows: Vec<Vec<Option<String>>>,
    index: usize,
}

impl ExcelCursor {
    pub fn open(path: &Path, sheet: &str, skip_rows: u32) -> Result<Self> {
        let mut workbook = calamine::open_workbook_auto(path)
            .map_err(|err| Error::msg(format!("Could not open the workbook: {err}")))?;
        let range = workbook.worksheet_range(sheet).map_err(|err| {
            Error::msg(format!("Sheet \"{sheet}\" could not be read: {err}"))
        })?;
        let mut raw = range.rows();
        for _ in 0..skip_rows {
            if raw.next().is_none() {
                return Err(Error::msg(format!(
                    "Sheet \"{sheet}\" does not have {skip_rows} header rows to skip"
                )));
            }
        }
        let Some(header) = raw.next() else {
            return Err(Error::msg(format!("Sheet \"{sheet}\" has no header row")));
        };
        let mut used = Vec::new();
        let mut columns = Vec::new();
        for (index, cell) in header.iter().enumerate() {
            let text = excel_cell(cell).unwrap_or_default();
            let name = if text.trim().is_empty() {
                sanitize_ident("", index + 1, &used)
            } else {
                sanitize_ident(text.trim(), index + 1, &used)
            };
            used.push(name.clone());
            columns.push(name);
        }
        while columns.last().is_some_and(|name| name.starts_with("col_"))
            && header
                .get(columns.len() - 1)
                .and_then(excel_cell)
                .is_none()
        {
            columns.pop();
        }
        if columns.is_empty() {
            return Err(Error::msg(format!("Sheet \"{sheet}\" has no columns")));
        }
        let width = columns.len();
        let mut rows = Vec::new();
        for row in raw {
            let mut cells = Vec::with_capacity(width);
            let mut any = false;
            for index in 0..width {
                let cell = row.get(index).and_then(excel_cell);
                if cell.is_some() {
                    any = true;
                }
                cells.push(cell);
            }
            if any {
                rows.push(cells);
            }
        }
        Ok(Self {
            columns,
            rows,
            index: 0,
        })
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn next_batch(&mut self, limit: usize) -> Result<Vec<Vec<Option<String>>>> {
        if self.index >= self.rows.len() || limit == 0 {
            return Ok(Vec::new());
        }
        let end = (self.index + limit).min(self.rows.len());
        let batch = self.rows[self.index..end].to_vec();
        self.index = end;
        Ok(batch)
    }
}

fn excel_cell(cell: &calamine::Data) -> Option<String> {
    match cell {
        calamine::Data::Empty => None,
        calamine::Data::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        calamine::Data::Float(value) => Some(format_float(*value)),
        calamine::Data::Int(value) => Some(value.to_string()),
        calamine::Data::Bool(value) => Some(value.to_string()),
        calamine::Data::DateTime(value) => Some(format_excel_date(value)),
        calamine::Data::DateTimeIso(text) | calamine::Data::DurationIso(text) => {
            Some(text.clone())
        }
        calamine::Data::Error(err) => Some(format!("{err:?}")),
    }
}

fn format_float(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        let text = format!("{value}");
        text
    }
}

fn format_excel_date(value: &calamine::ExcelDateTime) -> String {
    value
        .as_datetime()
        .map(|date| date.to_string())
        .unwrap_or_else(|| value.as_f64().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_temp(name: &str, bytes: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        (dir, path)
    }

    #[test]
    fn jsonl_unions_keys_and_stores_nested_text() {
        let (_dir, path) = write_temp(
            "people.jsonl",
            "{\"name\":\"Ada\",\"city\":\"London\"}\n{\"name\":\"Grace\",\"note\":{\"role\":\"admiral\"},\"extra\":null}\n",
        );
        let mut cursor = RecordCursor::json_lines(&path).unwrap();
        assert_eq!(cursor.columns(), ["name", "city", "note", "extra"]);
        let rows = cursor.next_batch(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][1].as_deref(), Some("London"));
        assert_eq!(rows[0][2], None);
        assert_eq!(rows[1][2].as_deref(), Some("{\"role\":\"admiral\"}"));
        assert_eq!(rows[1][3], None);
        assert!(cursor.next_batch(10).unwrap().is_empty());
    }

    #[test]
    fn json_array_and_root_field() {
        let (_dir, path) = write_temp(
            "people.json",
            "[{\"id\":1,\"name\":\"Ada\"},{\"id\":2,\"city\":\"Paris\"}]",
        );
        let mut cursor = RecordCursor::json_array(&path, "").unwrap();
        assert_eq!(cursor.columns(), ["id", "name", "city"]);
        let rows = cursor.next_batch(10).unwrap();
        assert_eq!(rows[0][0].as_deref(), Some("1"));
        assert_eq!(rows[1][1], None);
        assert_eq!(rows[1][2].as_deref(), Some("Paris"));

        let (_dir, path) = write_temp(
            "wrapped.json",
            "{\"meta\":{\"ok\":true},\"items\":[{\"name\":\"Ada\"},{\"name\":\"Grace\",\"city\":\"NY\"}],\"tail\":1}",
        );
        let mut cursor = RecordCursor::json_array(&path, "items").unwrap();
        let rows = cursor.next_batch(10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][1].as_deref(), Some("NY"));
    }

    #[test]
    fn json_object_without_root_is_an_error() {
        let (_dir, path) = write_temp("obj.json", "{\"name\":\"Ada\"}");
        let err = match RecordCursor::json_array(&path, "") {
            Ok(_) => panic!("an object without a root field should fail"),
            Err(err) => err,
        };
        assert!(err.to_string().contains("root"), "{err}");
    }

    #[test]
    fn later_jsonl_keys_are_not_added_after_the_sample() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wide.jsonl");
        let mut file = std::fs::File::create(&path).unwrap();
        for index in 0..3 {
            writeln!(file, "{{\"id\":{index}}}").unwrap();
        }
        writeln!(file, "{{\"id\":9,\"late\":true}}").unwrap();
        let mut cursor = RecordCursor::new(
            RecordIncoming::Lines(BufReader::new(File::open(&path).unwrap())),
            3,
        );
        cursor.preload().unwrap();
        assert_eq!(cursor.columns(), ["id"]);
        let mut count = 0;
        loop {
            let batch = cursor.next_batch(2).unwrap();
            if batch.is_empty() {
                break;
            }
            count += batch.len();
            assert!(batch.iter().all(|row| row.len() == 1));
        }
        assert_eq!(count, 4);
    }

    #[test]
    fn xml_items_union_child_elements() {
        let (_dir, path) = write_temp(
            "people.xml",
            "<root><row><name>Ada</name><city>London</city></row><row><name>Grace</name><title>Admiral</title></row></root>",
        );
        let mut cursor = RecordCursor::xml_items(&path, "row").unwrap();
        assert_eq!(cursor.columns(), ["name", "city", "title"]);
        let rows = cursor.next_batch(10).unwrap();
        assert_eq!(rows[0][0].as_deref(), Some("Ada"));
        assert_eq!(rows[1][2].as_deref(), Some("Admiral"));
        assert_eq!(rows[1][1], None);
    }

    #[test]
    fn excel_sheets_skip_rows_and_keep_every_data_row() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.xlsx");
        let mut book = rust_xlsxwriter::Workbook::new();
        for (name, count) in [("Jan", 2u32), ("Feb", 3u32), ("Mar", 1u32)] {
            let sheet = book.add_worksheet().set_name(name).unwrap();
            sheet.write_string(0, 0, "skip-me").unwrap();
            sheet.write_string(1, 0, "name").unwrap();
            sheet.write_string(1, 1, "qty").unwrap();
            for row in 0..count {
                sheet
                    .write_string(2 + row, 0, &format!("n{row}"))
                    .unwrap();
                sheet.write_number(2 + row, 1, f64::from(row + 1)).unwrap();
            }
        }
        book.save(&path).unwrap();
        let names = excel_sheet_names(&path).unwrap();
        assert_eq!(names, ["Jan", "Feb", "Mar"]);
        let mut counts = Vec::new();
        for name in &names {
            let source = SourceRef::Excel {
                path: path.display().to_string(),
                sheet: name.clone(),
                skip_rows: 1,
            };
            let mut cursor = FileCursor::open(&source, &CsvOptions::default()).unwrap();
            assert_eq!(cursor.columns(), ["name", "qty"]);
            let mut rows = 0usize;
            loop {
                let batch = cursor.next_batch(2).unwrap();
                if batch.is_empty() {
                    break;
                }
                rows += batch.len();
            }
            counts.push(rows);
        }
        assert_eq!(counts, [2, 3, 1]);
    }
}
