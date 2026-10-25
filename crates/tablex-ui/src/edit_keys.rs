//! ⌘⌫ / Ctrl+Backspace routing and delete-to-line-start for text fields.
//!
//! The chord is consumed before widgets run. [`arm`] marks the frame, each
//! text field calls [`punch`] with its widget id, and only the field that
//! remembered the caret is edited. A focused field with no caret still arms
//! line-delete so the chord cannot fall through to dropping a table.

use eframe::egui::{self, text::CCursor, Id, TextEdit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandBackspace {
    /// Text focus: delete back to the character after the previous newline.
    DeleteToLineStart,
    /// Table data tab with a row selection: stage those rows for commit.
    StageDeleteRows,
    /// Nothing to edit and no row selection. Never drops a table.
    Ignore,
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
    show_edit(ui, id, text, false, build)
}

fn show_edit(
    ui: &mut egui::Ui,
    id: Id,
    text: &mut String,
    multiline: bool,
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
}
