//! Re-interpret cell bytes the way TablePlus "View Using Encoding" does.

use eframe::egui;
use tablex_core::CellValue;

use crate::theme;

use super::{TabKind, TableXApp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ViewEncoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Latin1,
    Windows1252,
    Ascii,
    Hex,
    Base64,
}

impl ViewEncoding {
    pub(super) fn all() -> [Self; 8] {
        [
            Self::Utf8,
            Self::Utf16Le,
            Self::Utf16Be,
            Self::Latin1,
            Self::Windows1252,
            Self::Ascii,
            Self::Hex,
            Self::Base64,
        ]
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Latin1 => "Latin-1 (ISO-8859-1)",
            Self::Windows1252 => "Windows-1252",
            Self::Ascii => "ASCII",
            Self::Hex => "Hex",
            Self::Base64 => "Base64",
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Utf16Le => "utf-16le",
            Self::Utf16Be => "utf-16be",
            Self::Latin1 => "latin-1",
            Self::Windows1252 => "windows-1252",
            Self::Ascii => "ascii",
            Self::Hex => "hex",
            Self::Base64 => "base64",
        }
    }

    pub(super) fn parse(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "utf-16le" | "utf16le" => Self::Utf16Le,
            "utf-16be" | "utf16be" => Self::Utf16Be,
            "latin-1" | "latin1" | "iso-8859-1" => Self::Latin1,
            "windows-1252" | "cp1252" => Self::Windows1252,
            "ascii" => Self::Ascii,
            "hex" => Self::Hex,
            "base64" => Self::Base64,
            _ => Self::Utf8,
        }
    }
}

/// Bytes to feed the decoder.
///
/// Postgres `bytea` hex (`\xDEAD`) is decoded. Everything else is the text's
/// UTF-8 bytes, which is what the drivers already stored.
pub(super) fn source_bytes(text: &str) -> Vec<u8> {
    if let Some(raw) = text.strip_prefix("\\x") {
        if raw.len() >= 2 && raw.len() % 2 == 0 && raw.bytes().all(is_hex) {
            if let Some(bytes) = decode_hex(raw) {
                return bytes;
            }
        }
    }
    text.as_bytes().to_vec()
}

pub(super) fn decode(encoding: ViewEncoding, bytes: &[u8]) -> String {
    match encoding {
        ViewEncoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        ViewEncoding::Utf16Le => decode_utf16(bytes, false),
        ViewEncoding::Utf16Be => decode_utf16(bytes, true),
        ViewEncoding::Latin1 => bytes.iter().map(|byte| char::from(*byte)).collect(),
        ViewEncoding::Windows1252 => bytes.iter().map(|byte| cp1252(*byte)).collect(),
        ViewEncoding::Ascii => bytes
            .iter()
            .map(|byte| {
                if byte.is_ascii_graphic() || *byte == b' ' || *byte == b'\n' || *byte == b'\t' {
                    char::from(*byte)
                } else {
                    '·'
                }
            })
            .collect(),
        ViewEncoding::Hex => hex_dump(bytes),
        ViewEncoding::Base64 => base64_encode(bytes),
    }
}

fn is_hex(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    let chars: Vec<u8> = text.bytes().collect();
    let mut out = Vec::with_capacity(chars.len() / 2);
    let mut index = 0;
    while index + 1 < chars.len() {
        let hi = hex_val(chars[index])?;
        let lo = hex_val(chars[index + 1])?;
        out.push((hi << 4) | lo);
        index += 2;
    }
    Some(out)
}

fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_utf16(bytes: &[u8], big_endian: bool) -> String {
    let mut bytes = bytes;
    if bytes.len() >= 2 {
        let bom = if big_endian {
            bytes[0] == 0xFE && bytes[1] == 0xFF
        } else {
            bytes[0] == 0xFF && bytes[1] == 0xFE
        };
        if bom {
            bytes = &bytes[2..];
        }
    }
    let mut units = Vec::with_capacity(bytes.len() / 2);
    let mut index = 0;
    while index + 1 < bytes.len() {
        let unit = if big_endian {
            u16::from_be_bytes([bytes[index], bytes[index + 1]])
        } else {
            u16::from_le_bytes([bytes[index], bytes[index + 1]])
        };
        units.push(unit);
        index += 2;
    }
    String::from_utf16_lossy(&units)
}

fn cp1252(byte: u8) -> char {
    match byte {
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x8E => '\u{017D}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9E => '\u{017E}',
        0x9F => '\u{0178}',
        0x81 | 0x8D | 0x8F | 0x90 => '\u{FFFD}',
        _ => char::from(byte),
    }
}

fn hex_dump(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    let mut lines = Vec::new();
    for (offset, chunk) in bytes.chunks(16).enumerate() {
        let mut hex = String::new();
        let mut ascii = String::new();
        for (index, byte) in chunk.iter().enumerate() {
            if index == 8 {
                hex.push(' ');
            }
            hex.push_str(&format!("{byte:02x} "));
            ascii.push(if byte.is_ascii_graphic() || *byte == b' ' {
                char::from(*byte)
            } else {
                '.'
            });
        }
        lines.push(format!("{offset:08x}  {hex:<49} {ascii}"));
    }
    lines.join("\n")
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHA: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut index = 0;
    while index + 3 <= bytes.len() {
        let n = ((bytes[index] as u32) << 16)
            | ((bytes[index + 1] as u32) << 8)
            | (bytes[index + 2] as u32);
        out.push(ALPHA[((n >> 18) & 63) as usize] as char);
        out.push(ALPHA[((n >> 12) & 63) as usize] as char);
        out.push(ALPHA[((n >> 6) & 63) as usize] as char);
        out.push(ALPHA[(n & 63) as usize] as char);
        index += 3;
    }
    let rest = bytes.len() - index;
    if rest == 1 {
        let n = (bytes[index] as u32) << 16;
        out.push(ALPHA[((n >> 18) & 63) as usize] as char);
        out.push(ALPHA[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rest == 2 {
        let n = ((bytes[index] as u32) << 16) | ((bytes[index + 1] as u32) << 8);
        out.push(ALPHA[((n >> 18) & 63) as usize] as char);
        out.push(ALPHA[((n >> 12) & 63) as usize] as char);
        out.push(ALPHA[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

impl TableXApp {
    pub(super) fn open_encoding_view(&mut self) {
        self.encoding_open = true;
        self.refresh_encoding_source();
    }

    pub(super) fn show_encoding_view(&mut self) {
        if !self.encoding_open {
            return;
        }
        self.refresh_encoding_source();
        let mut open = true;
        let mut chosen = self.view_encoding;
        let mut copy = false;
        let title = if self.encoding_title.is_empty() {
            "View Using Encoding".to_string()
        } else {
            format!("View Using Encoding — {}", self.encoding_title)
        };
        let text = self.encoding_text.clone();
        let ctx = self.ctx.clone();
        egui::Window::new(title)
            .id(egui::Id::unique("view-encoding"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(460.0)
            .min_width(460.0)
            .max_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .show(&ctx, |ui| {
                ui.set_min_width(428.0);
                ui.set_max_width(428.0);
                egui::ComboBox::from_id_salt("view-encoding-choice")
                    .selected_text(chosen.label())
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for encoding in ViewEncoding::all() {
                            crate::widgets::combo_select(
                                ui,
                                &mut chosen,
                                encoding,
                                encoding.label(),
                            );
                        }
                    });
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .id_salt("view-encoding-body")
                    .max_height(360.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(text.as_str()).font(theme::mono(12.0)),
                            )
                            .selectable(true),
                        );
                    });
                ui.add_space(8.0);
                if ui.button("Copy").clicked() {
                    copy = true;
                }
            });
        if chosen != self.view_encoding {
            self.view_encoding = chosen;
            self.store.set_view_encoding(chosen.as_str());
            let _ = self.store.save();
            if !self.encoding_null {
                self.encoding_text = decode(chosen, &self.encoding_bytes);
            }
        }
        if copy {
            let copied = self.encoding_text.clone();
            self.ctx.copy_text(copied);
            self.push_toast("Copied.");
        }
        if !open {
            self.encoding_open = false;
        }
    }

    fn refresh_encoding_source(&mut self) {
        let (title, text, is_null) = self.encoding_source();
        self.encoding_title = title;
        self.encoding_null = is_null;
        if is_null {
            self.encoding_bytes.clear();
            self.encoding_text = "NULL".into();
            return;
        }
        self.encoding_bytes = source_bytes(&text);
        self.encoding_text = if text.is_empty() {
            "The selection is empty.".into()
        } else {
            decode(self.view_encoding, &self.encoding_bytes)
        };
    }

    fn encoding_source(&self) -> (String, String, bool) {
        if let Some((tab_id, row, col)) = self.encoding_focus {
            if let Some(found) = self.cell_text(tab_id, row, col) {
                return found;
            }
        }
        if let Some(tab) = self.tabs.get(self.active_tab) {
            let row = self
                .selected_rows
                .get(&tab.id)
                .and_then(|rows| rows.first().copied())
                .unwrap_or(0);
            if let Some(found) = self.cell_text(tab.id, row, 0) {
                return found;
            }
            if tab.kind == TabKind::Query && !tab.sql.is_empty() {
                return (tab.title.clone(), tab.sql.clone(), false);
            }
            if !tab.title.is_empty() {
                return (tab.title.clone(), String::new(), false);
            }
        }
        ("Value".into(), String::new(), false)
    }

    fn cell_text(&self, tab_id: u64, row: usize, col: usize) -> Option<(String, String, bool)> {
        let tab = self.tabs.iter().find(|tab| tab.id == tab_id)?;
        let set = tab.result.as_ref()?;
        let cell = set.rows.get(row)?.get(col)?;
        let name = set
            .columns
            .get(col)
            .map(|column| column.name.as_str())
            .unwrap_or("value");
        let title = format!("{} · {name}", tab.title);
        match cell {
            CellValue::Null => Some((title, String::new(), true)),
            CellValue::Text(text) => Some((title, text.clone(), false)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin1_and_hex_and_base64_round_trip_bytes() {
        let bytes = b"caf\xe9";
        let latin = decode(ViewEncoding::Latin1, bytes);
        assert_eq!(latin.chars().last(), Some('\u{00e9}'));
        assert!(decode(ViewEncoding::Hex, b"Hi").contains("48 69"));
        assert_eq!(decode(ViewEncoding::Base64, b"hi"), "aGk=");
        assert_eq!(decode(ViewEncoding::Utf8, "héllo".as_bytes()), "héllo");
    }

    #[test]
    fn utf16_and_bytea_hex() {
        let le: Vec<u8> = "Ab"
            .encode_utf16()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        assert_eq!(decode(ViewEncoding::Utf16Le, &le), "Ab");
        let raw = source_bytes("\\x6869");
        assert_eq!(raw, b"hi");
        assert_eq!(source_bytes("hi"), b"hi");
    }

    #[test]
    fn windows1252_euro() {
        assert_eq!(decode(ViewEncoding::Windows1252, &[0x80]), "€");
        assert_eq!(ViewEncoding::parse("hex"), ViewEncoding::Hex);
    }
}
