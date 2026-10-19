use eframe::egui::{self, text::LayoutJob, Color32, FontId, Galley, TextFormat};
use std::sync::Arc;

use crate::theme;

/// A small SQL highlighter for the query editor. It is lexical only.
pub fn layout(ui: &egui::Ui, text: &str) -> Arc<Galley> {
    let mut job = job(text, ui.visuals().dark_mode);
    job.wrap.max_width = f32::INFINITY;
    ui.ctx().fonts_mut(|fonts| fonts.layout_job(job))
}

pub(crate) fn job(text: &str, dark: bool) -> LayoutJob {
    let (normal, keyword, comment, string, number, ident) = if dark {
        (
            theme::hex(0xd7dae0),
            theme::hex(0x6cb6ff),
            theme::hex(0x7d8b7a),
            theme::hex(0xe6c07b),
            theme::hex(0xc9a0ff),
            theme::hex(0x8fce7a),
        )
    } else {
        (
            theme::hex(0x1f2328),
            theme::hex(0x0550ae),
            theme::hex(0x116329),
            theme::hex(0x0a3069),
            theme::hex(0x8250df),
            theme::hex(0x1a7f37),
        )
    };
    let normal = format_for(normal);
    let keyword = format_for(keyword);
    let comment = format_for(comment);
    let string = format_for(string);
    let number = format_for(number);
    let ident = format_for(ident);

    let mut job = LayoutJob::default();
    let mut chars = text.char_indices().peekable();
    while let Some((start, ch)) = chars.next() {
        if ch == '-' && chars.peek().map(|(_, next)| *next) == Some('-') {
            chars.next();
            let end = take_until(&mut chars, text.len(), |c| c == '\n');
            push(&mut job, &text[start..end], &comment);
            continue;
        }
        if ch == '/' && chars.peek().map(|(_, next)| *next) == Some('*') {
            chars.next();
            let mut end = text.len();
            while let Some((index, next)) = chars.next() {
                if next == '*' && chars.peek().map(|(_, c)| *c) == Some('/') {
                    let (close, _) = chars.next().unwrap();
                    end = close + 1;
                    break;
                }
                end = index + next.len_utf8();
            }
            push(&mut job, &text[start..end], &comment);
            continue;
        }
        if ch == '\'' || ch == '"' || ch == '`' {
            let end = take_quoted(&mut chars, text.len(), ch);
            let format = if ch == '\'' { &string } else { &ident };
            push(&mut job, &text[start..end], format);
            continue;
        }
        if ch.is_ascii_digit() {
            let end = take_while(&mut chars, text.len(), |c| c.is_ascii_digit() || c == '.');
            push(&mut job, &text[start..end], &number);
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let end = take_while(&mut chars, text.len(), |c| {
                c.is_ascii_alphanumeric() || c == '_'
            });
            let word = &text[start..end];
            let format = if is_keyword(word) { &keyword } else { &normal };
            push(&mut job, word, format);
            continue;
        }
        let end = start + ch.len_utf8();
        push(&mut job, &text[start..end], &normal);
    }
    job
}

fn format_for(color: Color32) -> TextFormat {
    TextFormat {
        font_id: FontId::monospace(13.0),
        color,
        ..Default::default()
    }
}

fn push(job: &mut LayoutJob, text: &str, format: &TextFormat) {
    job.append(text, 0.0, format.clone());
}

fn take_until(
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    len: usize,
    stop: impl Fn(char) -> bool,
) -> usize {
    let mut end = len;
    for (index, ch) in chars.by_ref() {
        if stop(ch) {
            return index;
        }
        end = index + ch.len_utf8();
    }
    end
}

fn take_while(
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    len: usize,
    keep: impl Fn(char) -> bool,
) -> usize {
    let mut end = len;
    while let Some((index, ch)) = chars.peek().copied() {
        if !keep(ch) {
            return index;
        }
        chars.next();
        end = index + ch.len_utf8();
    }
    end
}

fn take_quoted(
    chars: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    len: usize,
    quote: char,
) -> usize {
    let mut end = len;
    while let Some((index, ch)) = chars.next() {
        end = index + ch.len_utf8();
        if ch == quote {
            if chars.peek().map(|(_, next)| *next) == Some(quote) {
                chars.next();
                continue;
            }
            break;
        }
    }
    end
}

fn is_keyword(word: &str) -> bool {
    matches!(
        word.to_ascii_lowercase().as_str(),
        "select"
            | "from"
            | "where"
            | "and"
            | "or"
            | "not"
            | "insert"
            | "into"
            | "values"
            | "update"
            | "set"
            | "delete"
            | "create"
            | "table"
            | "view"
            | "drop"
            | "alter"
            | "join"
            | "left"
            | "right"
            | "inner"
            | "outer"
            | "full"
            | "on"
            | "group"
            | "by"
            | "order"
            | "limit"
            | "offset"
            | "as"
            | "distinct"
            | "with"
            | "null"
            | "is"
            | "in"
            | "like"
            | "between"
            | "union"
            | "all"
            | "having"
            | "case"
            | "when"
            | "then"
            | "else"
            | "end"
            | "primary"
            | "key"
            | "foreign"
            | "references"
            | "index"
            | "if"
            | "exists"
            | "pragma"
            | "explain"
            | "show"
            | "desc"
            | "asc"
            | "count"
            | "sum"
            | "avg"
            | "min"
            | "max"
    )
}
