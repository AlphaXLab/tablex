//! ⌘⌫ / Ctrl+Backspace routing and delete-to-line-start for text fields.
//!
//! The chord is consumed before widgets run. [`arm`] marks the frame, each
//! text field calls [`punch`] with its widget id, and only the field that
//! remembered the caret is edited. A focused field with no caret still arms
//! line-delete so the chord cannot fall through to dropping a table.

use eframe::egui::{self, text::CCursor, text::CCursorRange, Id, TextEdit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandBackspace {
    /// Text focus: delete back to the character after the previous newline.
    DeleteToLineStart,
    /// Table data tab with a row selection: stage those rows for commit.
    StageDeleteRows,
    /// Nothing to edit and no row selection. Never drops a table.
    Ignore,
}

#[cfg(test)]
fn mock_id() -> Id {
    Id::unique("tablex.clipboard.mock")
}

#[cfg(test)]
pub fn mock_clipboard(ctx: &egui::Context, text: &str) {
    ctx.data_mut(|d| d.insert_temp(mock_id(), text.to_string()));
}

/// Read text from platform/egui events, mock clipboard, or system clipboard.
pub fn read_clipboard(ctx: &egui::Context) -> Option<String> {
    let mut last = None;
    ctx.input(|input| {
        for event in &input.events {
            if let egui::Event::Paste(text) = event {
                if !text.is_empty() {
                    last = Some(text.clone());
                }
            }
        }
    });
    if last.is_some() {
        return last;
    }
    #[cfg(test)]
    if let Some(mocked) = ctx.data(|d| d.get_temp::<String>(mock_id())) {
        return Some(mocked);
    }
    arboard::Clipboard::new()
        .ok()?
        .get_text()
        .ok()
        .filter(|text| !text.is_empty())
}

/// Paste `pasted` into `text` replacing `char_range` selection or at cursor/end.
/// Returns the new cursor position.
pub fn paste_into_text(text: &mut String, pasted: &str, char_range: Option<CCursorRange>) -> usize {
    let (start, end) = if let Some(range) = char_range {
        let p = usize::from(range.primary.index);
        let s = usize::from(range.secondary.index);
        (p.min(s), p.max(s))
    } else {
        let len = text.chars().count();
        (len, len)
    };
    let chars: Vec<char> = text.chars().collect();
    let mut next = String::new();
    next.extend(chars[..start.min(chars.len())].iter());
    next.push_str(pasted);
    if end < chars.len() {
        next.extend(chars[end..].iter());
    }
    *text = next;
    start + pasted.chars().count()
}

/// Copy selected text if any selection exists.
pub fn copy_from_text(text: &str, char_range: Option<CCursorRange>) -> Option<String> {
    let range = char_range?;
    if range.is_empty() {
        return None;
    }
    let p = usize::from(range.primary.index);
    let s = usize::from(range.secondary.index);
    let start = p.min(s);
    let end = p.max(s);
    let chars: Vec<char> = text.chars().collect();
    Some(chars[start.min(chars.len())..end.min(chars.len())].iter().collect())
}

/// Cut selected text if any selection exists. Returns (cut_text, new_cursor).
pub fn cut_from_text(text: &mut String, char_range: Option<CCursorRange>) -> (Option<String>, usize) {
    let Some(range) = char_range else {
        return (None, text.chars().count());
    };
    if range.is_empty() {
        return (None, usize::from(range.primary.index));
    }
    let p = usize::from(range.primary.index);
    let s = usize::from(range.secondary.index);
    let start = p.min(s);
    let end = p.max(s);
    let chars: Vec<char> = text.chars().collect();
    let selected: String = chars[start.min(chars.len())..end.min(chars.len())].iter().collect();
    let mut next = String::new();
    next.extend(chars[..start.min(chars.len())].iter());
    if end < chars.len() {
        next.extend(chars[end..].iter());
    }
    *text = next;
    (Some(selected), start)
}

/// `text_focused` wins, even when the caret index is not known yet.
pub fn route_command_backspace(
    text_focused: bool,
    table_data: bool,
    rows_selected: bool,
) -> CommandBackspace {
    if text_focused {
        CommandBackspace::DeleteToLineStart
    } else if table_data && rows_selected {
        CommandBackspace::StageDeleteRows
    } else {
        CommandBackspace::Ignore
    }
}

/// Delete from `char_index` back through the current line, keeping the newline
/// that ends the previous line. Index is a character offset, not a byte offset.
pub fn delete_to_line_start(text: &str, char_index: usize) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let index = char_index.min(chars.len());
    let mut start = index;
    while start > 0 && chars[start - 1] != '\n' {
        start -= 1;
    }
    let mut next = String::new();
    next.extend(chars[..start].iter());
    next.extend(chars[index..].iter());
    (next, start)
}

fn armed_id() -> Id {
    #[allow(deprecated)]
    {
        Id::new("tablex-line-delete")
    }
}

fn caret_id() -> Id {
    #[allow(deprecated)]
    {
        Id::new("tablex-text-caret")
    }
}

#[derive(Clone)]
struct CaretMemo {
    id: Id,
    index: usize,
}

pub fn arm(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(armed_id(), true));
}

pub fn punch(ctx: &egui::Context, id: Id, text: &mut String) -> Option<usize> {
    let armed = ctx.data(|data| data.get_temp::<bool>(armed_id()).unwrap_or(false));
    if !armed {
        return None;
    }
    let memo = ctx.data(|data| data.get_temp::<CaretMemo>(caret_id()));
    let Some(memo) = memo else {
        ctx.data_mut(|data| data.remove_temp::<bool>(armed_id()));
        return None;
    };
    if memo.id != id {
        return None;
    }
    ctx.data_mut(|data| data.remove_temp::<bool>(armed_id()));
    let (next, cursor) = delete_to_line_start(text, memo.index);
    *text = next;
    Some(cursor)
}

pub fn finish(ctx: &egui::Context, id: Id, has_focus: bool, punched: Option<usize>) {
    if let Some(index) = punched {
        if let Some(mut state) = TextEdit::load_state(ctx, id) {
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(CCursor::new(index))));
            state.store(ctx, id);
        }
    }
    if has_focus {
        if let Some(state) = TextEdit::load_state(ctx, id) {
            if let Some(range) = state.cursor.char_range() {
                ctx.data_mut(|data| {
                    data.insert_temp(
                        caret_id(),
                        CaretMemo {
                            id,
                            index: usize::from(range.primary.index),
                        },
                    );
                });
            }
        }
    }
}

pub fn show_singleline(
    ui: &mut egui::Ui,
    id: Id,
    text: &mut String,
    build: impl FnOnce(TextEdit<'_>) -> TextEdit<'_>,
) -> egui::Response {
    show_edit(ui, id, text, false, false, build)
}

pub fn show_singleline_password(
    ui: &mut egui::Ui,
    id: Id,
    text: &mut String,
    build: impl FnOnce(TextEdit<'_>) -> TextEdit<'_>,
) -> egui::Response {
    show_edit(ui, id, text, false, true, build)
}

fn show_edit(
    ui: &mut egui::Ui,
    id: Id,
    text: &mut String,
    multiline: bool,
    is_password: bool,
    build: impl FnOnce(TextEdit<'_>) -> TextEdit<'_>,
) -> egui::Response {
    let punched = punch(ui.ctx(), id, text);
    let edit = if multiline {
        TextEdit::multiline(text)
    } else {
        TextEdit::singleline(text)
    };
    let response = ui.add(build(edit).id(id));
    finish(ui.ctx(), id, response.has_focus(), punched);

    response.context_menu(|ui| {
        let state = TextEdit::load_state(ui.ctx(), id);
        let char_range = state.as_ref().and_then(|s| s.cursor.char_range());
        let has_selection = !is_password && char_range.is_some_and(|r| !r.is_empty());

        if ui.add_enabled(has_selection, egui::Button::new("Cut")).clicked() {
            let (cut_text, new_cursor) = cut_from_text(text, char_range);
            if let Some(cut_text) = cut_text {
                ui.ctx().copy_text(cut_text);
                let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(new_cursor))));
                state.store(ui.ctx(), id);
            }
            ui.close();
        }

        if ui.add_enabled(has_selection, egui::Button::new("Copy")).clicked() {
            if let Some(copied) = copy_from_text(text, char_range) {
                ui.ctx().copy_text(copied);
            }
            ui.close();
        }

        let clipboard_text = read_clipboard(ui.ctx());
        let can_paste = clipboard_text.is_some();
        if ui.add_enabled(can_paste, egui::Button::new("Paste")).clicked() {
            if let Some(pasted) = clipboard_text {
                let new_cursor = paste_into_text(text, &pasted, char_range);
                let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(new_cursor))));
                state.store(ui.ctx(), id);
            }
            ui.close();
        }

        ui.separator();

        if ui.add_enabled(!text.is_empty(), egui::Button::new("Select All")).clicked() {
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::select_all_str(text)));
            state.store(ui.ctx(), id);
            ui.close();
        }
    });

    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_backspace_never_drops_a_table() {
        assert_eq!(
            route_command_backspace(true, true, true),
            CommandBackspace::DeleteToLineStart
        );
        assert_eq!(
            route_command_backspace(false, true, true),
            CommandBackspace::StageDeleteRows
        );
        assert_eq!(
            route_command_backspace(false, true, false),
            CommandBackspace::Ignore
        );
        assert_eq!(
            route_command_backspace(false, false, true),
            CommandBackspace::Ignore
        );
        // A focused field with an unknown caret still line-deletes.
        assert_eq!(
            route_command_backspace(true, false, false),
            CommandBackspace::DeleteToLineStart
        );
    }

    #[test]
    fn delete_to_line_start_stops_at_the_previous_newline() {
        let (text, cursor) = delete_to_line_start("hello\nworld", 11);
        assert_eq!(text, "hello\n");
        assert_eq!(cursor, 6);
        let (text, cursor) = delete_to_line_start("hello", 5);
        assert_eq!(text, "");
        assert_eq!(cursor, 0);
        let (text, cursor) = delete_to_line_start("ab\ncd", 5);
        assert_eq!(text, "ab\n");
        assert_eq!(cursor, 3);
        let (text, cursor) = delete_to_line_start("ab\ncd", 4);
        assert_eq!(text, "ab\nd");
        assert_eq!(cursor, 3);
        let (text, cursor) = delete_to_line_start("héllo", 5);
        assert_eq!(text, "");
        assert_eq!(cursor, 0);
        let (text, cursor) = delete_to_line_start("ab\ncd", 0);
        assert_eq!(text, "ab\ncd");
        assert_eq!(cursor, 0);
    }

    #[test]
    fn paste_into_text_handles_cursor_and_selection() {
        let mut s = "hello world".to_string();
        let cur = paste_into_text(&mut s, " beautiful", Some(CCursorRange::one(CCursor::new(5))));
        assert_eq!(s, "hello beautiful world");
        assert_eq!(cur, 15);

        // Replace selection
        let cur2 = paste_into_text(
            &mut s,
            "there",
            Some(CCursorRange::two(CCursor::new(6), CCursor::new(15))),
        );
        assert_eq!(s, "hello there world");
        assert_eq!(cur2, 11);

        // Append when no range
        let mut empty = String::new();
        let cur3 = paste_into_text(&mut empty, "root", None);
        assert_eq!(empty, "root");
        assert_eq!(cur3, 4);
    }

    #[test]
    fn copy_and_cut_from_text() {
        let s = "hello world";
        let copied = copy_from_text(s, Some(CCursorRange::two(CCursor::new(0), CCursor::new(5))));
        assert_eq!(copied, Some("hello".to_string()));

        let empty = copy_from_text(s, Some(CCursorRange::one(CCursor::new(3))));
        assert_eq!(empty, None);

        let mut cut_str = "hello world".to_string();
        let (cut, cur) = cut_from_text(
            &mut cut_str,
            Some(CCursorRange::two(CCursor::new(5), CCursor::new(11))),
        );
        assert_eq!(cut, Some(" world".to_string()));
        assert_eq!(cut_str, "hello");
        assert_eq!(cur, 5);
    }
}
