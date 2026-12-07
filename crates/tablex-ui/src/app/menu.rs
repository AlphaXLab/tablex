//! TablePlus-style menu bar: File, Edit, View, Connection, Navigate.
//!
//! Shortcuts use egui's command modifier (Cmd on macOS, Ctrl on Linux and Windows).
//! Chords that are Control+Command on macOS use Ctrl+Alt+Shift elsewhere so they
//! do not collapse into a plain Ctrl shortcut.

use eframe::egui::{self, Color32, Frame, Key, KeyboardShortcut, Margin, Modifiers};
use tablex_core::SourceKind;
use uuid::Uuid;

use super::{Screen, TabKind, TableMode, TableXApp};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum MenuAction {
    Open,
    OpenRecent(Uuid),
    SaveAs,
    NewWorkspace,
    NewSql,
    Backup,
    Restore,
    ExportTables,
    ExportColumns,
    ImportCsv,
    ImportTsv,
    ImportJson,
    ImportExcel,
    ImportSql,
    OpenImportJob,
    SaveImportJob,
    Close,
    Undo,
    Redo,
    Commit,
    Discard,
    Preview,
    AddRow,
    Duplicate,
    Cut,
    Copy,
    CopyCsv,
    CopySql,
    CopyCells,
    Paste,
    PasteCells,
    Delete,
    SelectAll,
    LineComment,
    BlockComment,
    FontUp,
    FontDown,
    Find,
    FindReplace,
    FindNext,
    FindPrev,
    FindItems,
    ToggleLeft,
    ToggleRight,
    ToggleBottom,
    ToggleResults,
    FullScreen,
    NewConnection,
    EditConnection,
    OpenDatabase,
    OpenConnection,
    RunCurrent,
    RunAll,
    Encoding,
    ReloadWorkspace,
    ReloadTab,
    Reconnect,
    Disconnect,
    OpenAnything,
    NewTab,
    CloseTab,
    CloseAllTabs,
    ShowData,
    ShowStructure,
    NextPane,
    PrevPane,
    Back,
    Forward,
    NextTab,
    PrevTab,
    SelectTab(usize),
    NextWorkspace,
    PrevWorkspace,
    SplitRight,
    SplitDown,
    ClosePane,
    UnsplitAll,
    Settings,
    Shortcuts,
}

impl MenuAction {
    pub(super) fn id(&self) -> String {
        match self {
            Self::Open => "open",
            Self::OpenRecent(id) => return format!("open-recent:{id}"),
            Self::SaveAs => "save-as",
            Self::NewWorkspace => "new-workspace",
            Self::NewSql => "new-sql",
            Self::Backup => "backup",
            Self::Restore => "restore",
            Self::ExportTables => "export-tables",
            Self::ExportColumns => "export-columns",
            Self::ImportCsv => "import-csv",
            Self::ImportTsv => "import-tsv",
            Self::ImportJson => "import-json",
            Self::ImportExcel => "import-excel",
            Self::ImportSql => "import-sql",
            Self::OpenImportJob => "open-import-job",
            Self::SaveImportJob => "save-import-job",
            Self::Close => "close",
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::Commit => "commit",
            Self::Discard => "discard",
            Self::Preview => "preview",
            Self::AddRow => "add-row",
            Self::Duplicate => "duplicate",
            Self::Cut => "cut",
            Self::Copy => "copy",
            Self::CopyCsv => "copy-csv",
            Self::CopySql => "copy-sql",
            Self::CopyCells => "copy-cells",
            Self::Paste => "paste",
            Self::PasteCells => "paste-cells",
            Self::Delete => "delete",
            Self::SelectAll => "select-all",
            Self::LineComment => "line-comment",
            Self::BlockComment => "block-comment",
            Self::FontUp => "font-up",
            Self::FontDown => "font-down",
            Self::Find => "find",
            Self::FindReplace => "find-replace",
            Self::FindNext => "find-next",
            Self::FindPrev => "find-prev",
            Self::FindItems => "find-items",
            Self::ToggleLeft => "toggle-left",
            Self::ToggleRight => "toggle-right",
            Self::ToggleBottom => "toggle-bottom",
            Self::ToggleResults => "toggle-results",
            Self::FullScreen => "full-screen",
            Self::NewConnection => "new-connection",
            Self::EditConnection => "edit-connection",
            Self::OpenDatabase => "open-database",
            Self::OpenConnection => "open-connection",
            Self::RunCurrent => "run-current",
            Self::RunAll => "run-all",
            Self::Encoding => "encoding",
            Self::ReloadWorkspace => "reload-workspace",
            Self::ReloadTab => "reload-tab",
            Self::Reconnect => "reconnect",
            Self::Disconnect => "disconnect",
            Self::OpenAnything => "open-anything",
            Self::NewTab => "new-tab",
            Self::CloseTab => "close-tab",
            Self::CloseAllTabs => "close-all-tabs",
            Self::ShowData => "show-data",
            Self::ShowStructure => "show-structure",
            Self::NextPane => "next-pane",
            Self::PrevPane => "prev-pane",
            Self::Back => "back",
            Self::Forward => "forward",
            Self::NextTab => "next-tab",
            Self::PrevTab => "prev-tab",
            Self::SelectTab(index) => return format!("select-tab:{index}"),
            Self::NextWorkspace => "next-workspace",
            Self::PrevWorkspace => "prev-workspace",
            Self::SplitRight => "split-right",
            Self::SplitDown => "split-down",
            Self::ClosePane => "close-pane",
            Self::UnsplitAll => "unsplit-all",
            Self::Settings => "settings",
            Self::Shortcuts => "shortcuts",
        }
        .to_string()
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn from_id(id: &str) -> Option<Self> {
        if let Some(rest) = id.strip_prefix("open-recent:") {
            return uuid::Uuid::parse_str(rest).ok().map(Self::OpenRecent);
        }
        if let Some(rest) = id.strip_prefix("select-tab:") {
            return rest.parse().ok().map(Self::SelectTab);
        }
        Some(match id {
            "open" => Self::Open,
            "save-as" => Self::SaveAs,
            "new-workspace" => Self::NewWorkspace,
            "new-sql" => Self::NewSql,
            "backup" => Self::Backup,
            "restore" => Self::Restore,
            "export-tables" => Self::ExportTables,
            "export-columns" => Self::ExportColumns,
            "import-csv" => Self::ImportCsv,
            "import-tsv" => Self::ImportTsv,
            "import-json" => Self::ImportJson,
            "import-excel" => Self::ImportExcel,
            "import-sql" => Self::ImportSql,
            "open-import-job" => Self::OpenImportJob,
            "save-import-job" => Self::SaveImportJob,
            "close" => Self::Close,
            "undo" => Self::Undo,
            "redo" => Self::Redo,
            "commit" => Self::Commit,
            "discard" => Self::Discard,
            "preview" => Self::Preview,
            "add-row" => Self::AddRow,
            "duplicate" => Self::Duplicate,
            "cut" => Self::Cut,
            "copy" => Self::Copy,
            "copy-csv" => Self::CopyCsv,
            "copy-sql" => Self::CopySql,
            "copy-cells" => Self::CopyCells,
            "paste" => Self::Paste,
            "paste-cells" => Self::PasteCells,
            "delete" => Self::Delete,
            "select-all" => Self::SelectAll,
            "line-comment" => Self::LineComment,
            "block-comment" => Self::BlockComment,
            "font-up" => Self::FontUp,
            "font-down" => Self::FontDown,
            "find" => Self::Find,
            "find-replace" => Self::FindReplace,
            "find-next" => Self::FindNext,
            "find-prev" => Self::FindPrev,
            "find-items" => Self::FindItems,
            "toggle-left" => Self::ToggleLeft,
            "toggle-right" => Self::ToggleRight,
            "toggle-bottom" => Self::ToggleBottom,
            "toggle-results" => Self::ToggleResults,
            "full-screen" => Self::FullScreen,
            "new-connection" => Self::NewConnection,
            "edit-connection" => Self::EditConnection,
            "open-database" => Self::OpenDatabase,
            "open-connection" => Self::OpenConnection,
            "run-current" => Self::RunCurrent,
            "run-all" => Self::RunAll,
            "encoding" => Self::Encoding,
            "reload-workspace" => Self::ReloadWorkspace,
            "reload-tab" => Self::ReloadTab,
            "reconnect" => Self::Reconnect,
            "disconnect" => Self::Disconnect,
            "open-anything" => Self::OpenAnything,
            "new-tab" => Self::NewTab,
            "close-tab" => Self::CloseTab,
            "close-all-tabs" => Self::CloseAllTabs,
            "show-data" => Self::ShowData,
            "show-structure" => Self::ShowStructure,
            "next-pane" => Self::NextPane,
            "prev-pane" => Self::PrevPane,
            "back" => Self::Back,
            "forward" => Self::Forward,
            "next-tab" => Self::NextTab,
            "prev-tab" => Self::PrevTab,
            "next-workspace" => Self::NextWorkspace,
            "prev-workspace" => Self::PrevWorkspace,
            "split-right" => Self::SplitRight,
            "split-down" => Self::SplitDown,
            "close-pane" => Self::ClosePane,
            "unsplit-all" => Self::UnsplitAll,
            "settings" => Self::Settings,
            "shortcuts" => Self::Shortcuts,
            _ => return None,
        })
    }
}

impl TableXApp {
    pub(super) fn show_menu_bar(&mut self, ui: &mut egui::Ui) {
        let recent: Vec<(Uuid, String)> = self
            .recent
            .iter()
            .filter_map(|id| self.store.get(*id).map(|config| (*id, config.name.clone())))
            .collect();
        let model = super::menu_model::workspace_menu(
            &recent,
            self.tabs.len(),
            self.show_sidebar,
            self.show_inspector,
            self.show_log,
            self.show_results,
            self.can_undo_pending(),
            self.can_redo_pending(),
        );
        super::native_menu::sync(&model);
        if let Some(action) = super::native_menu::poll() {
            self.apply_menu(action);
        }
        if cfg!(target_os = "macos") {
            return;
        }
        let pal = crate::theme::palette(ui.visuals().dark_mode);
        let mut action = None;
        egui::Panel::top("menu-bar")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(pal.chrome)
                    .inner_margin(Margin::symmetric(8, 3)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().widgets.hovered.weak_bg_fill = pal.hover;
                ui.visuals_mut().widgets.active.weak_bg_fill = pal.hover;
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.spacing_mut().button_padding = egui::vec2(8.0, 3.0);
                    for bar in model.iter().filter(|bar| !bar.system) {
                        ui.menu_button(&bar.title, |ui| {
                            ui.set_min_width(280.0);
                            render_nodes(ui, &bar.items, &mut action);
                        });
                    }
                });
            });
        if let Some(action) = action {
            self.apply_menu(action);
        }
    }

    pub(super) fn handle_menu_shortcuts(&mut self) {
        // A click this frame is choosing a new cell. Drop keyboard focus first
        // so a focused Commit button cannot turn that frame's Space into
        // another save, and so Space is not swallowed as "the widget wants keys".
        self.surrender_focus_for_pointer_click();
        let editing = self.ctx.egui_wants_keyboard_input();
        // Any focused widget sets `editing`, including a selectable log label or
        // a button. Undo must still run unless a text field has the caret —
        // that field owns Ctrl+Z for its own buffer.
        let typing = self.ctx.text_edit_focused();
        let workspace = self.screen == Screen::Workspace;
        let table = self.active_table_index();
        let query = self.active_query_index();

        // Close a cell value menu on the first Escape, before any editor or
        // panel sees the key. The press must not cancel an in-progress edit,
        // clear the row selection, or discard staged changes.
        if egui::Popup::is_any_open(&self.ctx) && self.take(bare(Key::Escape)) {
            egui::Popup::close_all(&self.ctx);
            // Blur whatever the double-click focused so this press is not
            // spent only on clearing focus.
            self.ctx.memory_mut(|mem| {
                if let Some(id) = mem.focused() {
                    mem.surrender_focus(id);
                }
            });
        }

        // More specific chords first. consume_shortcut ignores extra Shift and Alt.
        if self.take(cmd_shift(Key::O)) {
            self.apply_menu(MenuAction::NewSql);
        } else if self.take(cmd(Key::O)) {
            self.apply_menu(MenuAction::Open);
        }
        if self.take(cmd(Key::Comma)) {
            self.apply_menu(MenuAction::Settings);
        }
        if self.take(cmd(Key::Space)) && workspace && query.is_some() {
            self.complete_force = true;
        }
        if self.take(cmd_shift(Key::S)) {
            self.apply_menu(MenuAction::SaveAs);
        } else if self.take_initial(cmd(Key::S)) {
            // Key-repeat of S after the save finishes used to call commit
            // again and toast "Nothing to commit." The repeat is still
            // consumed so it does not type into a field.
            self.apply_menu(MenuAction::Commit);
        }
        // Shift/Alt chords are consumed even while typing so they do not fall through
        // to the plain command (extra Shift and Alt are ignored by matches_logically).
        // Redo: Shift+Cmd/Ctrl+Z everywhere; also Ctrl/Cmd+Y (common on Windows/Linux).
        // Record the chord now and apply it after the grid. A Space toggle or
        // menu pick in this same frame has not been pushed yet; undoing first
        // reports "Nothing to undo." and leaves the amber edit in place.
        if self.take(cmd_shift(Key::Z)) || self.take(cmd(Key::Y)) {
            if !typing {
                self.defer_redo = true;
            }
        } else if !typing && self.take(cmd(Key::Z)) {
            self.defer_undo = true;
        }
        if self.take(cmd_shift(Key::P)) {
            if !editing {
                self.apply_menu(MenuAction::Preview);
            }
        } else if self.take(cmd(Key::P)) {
            self.apply_menu(MenuAction::OpenAnything);
        }
        if self.take(cmd_shift(Key::E)) {
            self.apply_menu(MenuAction::ExportTables);
        } else if self.take(cmd(Key::E)) {
            // TablePlus: ⌘E opens a new SQL tab. ⌘T (New Tab) does the same here.
            self.apply_menu(MenuAction::NewSql);
        }
        if self.take(cmd_shift(Key::K)) {
            self.apply_menu(MenuAction::OpenConnection);
        } else if self.take(cmd(Key::K)) {
            self.apply_menu(MenuAction::OpenDatabase);
        }
        if self.take(cmd_shift(Key::Enter)) {
            self.apply_menu(MenuAction::RunAll);
        } else if self.take(cmd(Key::Enter)) && workspace {
            // TablePlus runs the current statement. On a table tab the same chord reloads.
            self.apply_menu(MenuAction::RunCurrent);
        }
        if self.take(cmd_shift(Key::R)) {
            self.apply_menu(MenuAction::Reconnect);
        } else if self.take(cmd_alt(Key::R)) {
            self.apply_menu(MenuAction::ReloadTab);
        } else if self.take(cmd(Key::R)) {
            self.apply_menu(MenuAction::ReloadWorkspace);
        }
        if !editing && self.take(cmd_alt(Key::F)) {
            if workspace && table.is_some() {
                self.toggle_columns();
            } else {
                self.apply_menu(MenuAction::FindReplace);
            }
        } else if self.take(cmd_shift(Key::F)) {
            self.apply_menu(MenuAction::FindItems);
        } else if self.take(cmd(Key::F)) {
            if workspace && query.is_some() {
                self.open_sql_find();
            } else if !editing && workspace && table.is_some() {
                self.toggle_filters();
            } else if !editing {
                self.apply_menu(MenuAction::Find);
            }
        }
        if self.take(cmd_shift(Key::G)) {
            self.apply_menu(MenuAction::FindPrev);
        } else if self.take(cmd(Key::G)) {
            self.apply_menu(MenuAction::FindNext);
        }
        // Alt+Shift+Command (the Linux Control+Command stand-in) must win over
        // Shift+Command, which also matches when an extra Alt is held.
        let modal = self.is_modal_open();
        let grid_ready = !editing && !typing && !modal && workspace && table.is_some();
        if self.take(ctrl_cmd(Key::C)) {
            self.apply_menu(MenuAction::ToggleBottom);
        } else if grid_ready && self.take(cmd_shift(Key::C)) {
            self.apply_menu(MenuAction::CopyCells);
        } else if grid_ready && self.take(cmd(Key::C)) {
            self.apply_menu(MenuAction::Copy);
        }
        if grid_ready && self.take(cmd_shift(Key::V)) {
            self.apply_menu(MenuAction::PasteCells);
        } else if grid_ready && self.take(cmd(Key::V)) {
            self.apply_menu(MenuAction::Paste);
        }
        if grid_ready && self.take(cmd(Key::X)) {
            self.apply_menu(MenuAction::Cut);
        }
        if grid_ready && self.take(cmd(Key::A)) {
            self.apply_menu(MenuAction::SelectAll);
        }
        if !modal && workspace && self.take(cmd_shift(Key::Delete)) {
            self.apply_menu(MenuAction::Discard);
        } else if !editing && !modal && workspace && self.alt_delete() {
            self.open_truncate_confirm();
        } else if !editing && !modal && workspace && (self.take(cmd(Key::Backspace)) || self.take(cmd(Key::Delete))) {
            // ⌘⌫ / Ctrl+Backspace, and the old Ctrl+Del chord. Never DROP TABLE.
            self.apply_menu(MenuAction::Delete);
        }
        if self.take(cmd_shift(Key::Slash)) || self.take(bare(Key::F1)) {
            self.apply_menu(MenuAction::Shortcuts);
        } else if self.take(cmd_alt(Key::Slash)) {
            self.apply_menu(MenuAction::BlockComment);
        } else if self.take(cmd(Key::Slash)) {
            self.apply_menu(MenuAction::LineComment);
        }
        if self.take(cmd(Key::Equals)) {
            self.apply_menu(MenuAction::FontUp);
        }
        if self.take(cmd(Key::Minus)) {
            self.apply_menu(MenuAction::FontDown);
        }
        if self.take(cmd(Key::I)) {
            // TablePlus: ⌘I adds a row on a table and beautifies SQL in the editor.
            if query.is_some() {
                self.beautify_active_query();
            } else {
                self.apply_menu(MenuAction::AddRow);
            }
        }
        if self.take(cmd_shift(Key::D)) {
            self.apply_menu(MenuAction::SplitRight);
        } else if self.take(cmd_alt(Key::D)) {
            self.apply_menu(MenuAction::SplitDown);
        } else if !editing && self.take(cmd(Key::D)) {
            self.apply_menu(MenuAction::Duplicate);
        }
        if self.take(cmd(Key::N)) {
            self.apply_menu(MenuAction::NewWorkspace);
        }
        if self.take(cmd(Key::T)) {
            self.apply_menu(MenuAction::NewTab);
        }
        if self.take(cmd_shift(Key::W)) {
            self.apply_menu(MenuAction::ClosePane);
        } else if self.take(cmd(Key::W)) {
            self.apply_menu(MenuAction::CloseTab);
        }
        if self.take(cmd(Key::Num0)) {
            self.apply_menu(MenuAction::ToggleLeft);
        }
        for (index, key) in [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ]
        .into_iter()
        .enumerate()
        {
            if self.take(cmd(key)) {
                self.apply_menu(MenuAction::SelectTab(index));
            }
        }
        // Space toggles the right sidebar, unless a boolean cell is selected:
        // then it flips TRUE/FALSE the same way the cell menu does. An open
        // popup keeps the key so the menu can handle it. The toggle itself
        // runs after the grid: a click and Space in one frame (common after a
        // commit reload stalls input) must hit the cell that was just clicked,
        // not the cell that was active before the click.
        if !editing
            && workspace
            && !egui::Popup::is_any_open(&self.ctx)
            && self.take(bare(Key::Space))
        {
            self.defer_space = true;
        }
        if self.take(bare_ctrl(Key::Backtick)) {
            self.apply_menu(MenuAction::ToggleResults);
        }
        if self.take(fullscreen_shortcut()) {
            self.apply_menu(MenuAction::FullScreen);
        }
        if self.take(cmd_alt(Key::Period)) {
            self.apply_menu(MenuAction::Disconnect);
        }
        if self.take(ctrl_cmd(Key::CloseBracket)) {
            self.apply_menu(MenuAction::ShowStructure);
        } else if self.take(cmd_shift(Key::CloseBracket)) {
            self.apply_menu(MenuAction::NextWorkspace);
        } else if self.take(cmd_alt(Key::CloseBracket)) {
            self.apply_menu(MenuAction::NextPane);
        } else if self.take(cmd(Key::CloseBracket)) {
            self.apply_menu(MenuAction::NextTab);
        }
        if self.take(ctrl_cmd(Key::OpenBracket)) {
            self.apply_menu(MenuAction::ShowData);
        } else if self.take(cmd_shift(Key::OpenBracket)) {
            self.apply_menu(MenuAction::PrevWorkspace);
        } else if self.take(cmd_alt(Key::OpenBracket)) {
            self.apply_menu(MenuAction::PrevPane);
        } else if self.take(cmd(Key::OpenBracket)) {
            self.apply_menu(MenuAction::PrevTab);
        }
        if !editing && self.take(ctrl_cmd(Key::ArrowLeft)) {
            self.apply_menu(MenuAction::Back);
        }
        if !editing && self.take(ctrl_cmd(Key::ArrowRight)) {
            self.apply_menu(MenuAction::Forward);
        }
        if workspace {
            // Re-read after Close Tab. `table` was captured at the start of this
            // function, and closing the last tab in the pane leaves `self.tabs`
            // empty until the sibling pane is restored.
            if let Some(index) = self.active_table_index() {
                let panels = self.tabs[index].filters_open
                    || self.tabs[index].columns_open
                    || self.tabs[index].limit_open;
                if panels
                    && self
                        .ctx
                        .input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
                {
                    self.tabs[index].filters_open = false;
                    self.tabs[index].columns_open = false;
                    self.tabs[index].limit_open = false;
                }
            }
        }
        // After a grid click the filter field has released the keyboard.
        // Unmodified arrows move the cell. They must not also walk focus onto
        // a toolbar or footer button: Space would then hide that panel instead
        // of toggling a boolean or Quick Look.
        self.apply_grid_arrows();
    }

    fn apply_grid_arrows(&mut self) {
        if self.ctx.text_edit_focused()
            || egui::Popup::is_any_open(&self.ctx)
            || self.grid_edit.is_some()
            || self.field_editor.is_some()
        {
            return;
        }
        if self.open_anything.is_some()
            || self.path_prompt.is_some()
            || self.save_as_open
            || self.export_dialog.is_some()
            || self.settings_open
            || self.destructive.is_some()
            || self.rename_dialog.is_some()
            || self.clone_dialog.is_some()
            || self.dump_import.is_some()
        {
            return;
        }
        if self.screen != Screen::Workspace {
            return;
        }
        let Some(index) = self.active_table_index() else {
            return;
        };
        let Some((n_rows, n_cols)) = table_grid_shape(&self.tabs[index]) else {
            return;
        };
        let arrow = if self.take_plain(Key::ArrowDown) {
            Some(crate::grid::GridArrow::Down)
        } else if self.take_plain(Key::ArrowUp) {
            Some(crate::grid::GridArrow::Up)
        } else if self.take_plain(Key::ArrowRight) {
            Some(crate::grid::GridArrow::Right)
        } else if self.take_plain(Key::ArrowLeft) {
            Some(crate::grid::GridArrow::Left)
        } else {
            None
        };
        let Some(arrow) = arrow else {
            return;
        };
        // begin_pass already recorded this arrow as "move focus to the next
        // widget". Cancel that so the key only changes the selection.
        self.ctx
            .memory_mut(|mem| mem.move_focus(egui::FocusDirection::None));
        let tab_id = self.tabs[index].id;
        let current = self
            .encoding_focus
            .and_then(|(id, row, col)| (id == tab_id).then_some((row, col)))
            .or_else(|| {
                self.selected_rows
                    .get(&tab_id)
                    .and_then(|rows| rows.first().copied())
                    .map(|row| (row, 0))
            });
        let Some((row, col)) =
            crate::grid::grid_arrow_target(false, current, n_rows, n_cols, arrow)
        else {
            return;
        };
        self.encoding_focus = Some((tab_id, row, col));
        self.selected_rows.insert(tab_id, vec![row]);
        self.selection_anchor.insert(tab_id, row);
    }

    /// Unmodified key press. Extra Shift or Alt must not count: those belong
    /// to text selection and to the more specific shortcuts checked above.
    fn take_plain(&mut self, key: Key) -> bool {
        let hit = self.ctx.input(|input| !input.modifiers.any() && input.key_pressed(key));
        if hit {
            self.ctx
                .input_mut(|input| input.consume_key(Modifiers::NONE, key));
        }
        hit
    }

    fn take(&mut self, shortcut: KeyboardShortcut) -> bool {
        self.ctx
            .input_mut(|input| input.consume_shortcut(&shortcut))
    }

    /// Like [`Self::take`], but a key-repeat does not count. Repeats are still
    /// consumed so a held key cannot fire the command again on a later frame.
    fn take_initial(&mut self, shortcut: KeyboardShortcut) -> bool {
        consume_initial_press(&self.ctx, shortcut)
    }

    /// A primary click outside the focused widget gives the grid the keyboard.
    /// Clicking inside a text field keeps that field's caret.
    fn surrender_focus_for_pointer_click(&mut self) {
        let pos = self.ctx.input(|input| {
            if !input.pointer.primary_clicked() {
                return None;
            }
            input.pointer.interact_pos()
        });
        let Some(pos) = pos else {
            return;
        };
        let Some(id) = self.ctx.memory(|mem| mem.focused()) else {
            return;
        };
        if self
            .ctx
            .read_response(id)
            .is_some_and(|response| response.rect.contains(pos))
        {
            return;
        }
        self.ctx.memory_mut(|mem| mem.surrender_focus(id));
    }

    /// Alt+Delete / ⌥⌫. Extra modifiers are not ignored, unlike [`Self::take`].
    fn alt_delete(&mut self) -> bool {
        let hit = self.ctx.input(|input| {
            let modifiers = input.modifiers;
            modifiers.alt
                && !modifiers.command
                && !modifiers.shift
                && input.key_pressed(Key::Delete)
        });
        if hit {
            self.ctx.input_mut(|input| {
                input.consume_key(Modifiers::ALT, Key::Delete);
            });
        }
        hit
    }

    pub(super) fn apply_menu(&mut self, action: MenuAction) {
        let key = action.id();
        let pass = self.ctx.cumulative_pass_nr();
        if self
            .menu_guard
            .as_ref()
            .is_some_and(|(seen, seen_pass)| seen == &key && *seen_pass == pass)
        {
            return;
        }
        self.menu_guard = Some((key, pass));
        match action {
            MenuAction::Open => self.prompt_for(super::path_prompt::PathPurpose::OpenSqlite),
            MenuAction::OpenConnection => {
                self.screen = Screen::Welcome;
                self.push_toast("Choose a connection.");
            }
            MenuAction::OpenRecent(id) => self.connect_id(id),
            MenuAction::SaveAs => self.open_save_as(),
            MenuAction::NewWorkspace => self.prompt_new_workspace(),
            MenuAction::NextWorkspace => self.cycle_workspace(1),
            MenuAction::PrevWorkspace => self.cycle_workspace(-1),
            MenuAction::NewSql | MenuAction::NewTab => self.new_query(),
            MenuAction::Backup => self.backup_selected(),
            MenuAction::Restore => self.restore_selected(),
            MenuAction::ExportTables => self.open_export_from_menu(false),
            MenuAction::ExportColumns => self.open_export_from_menu(true),
            MenuAction::ImportCsv => {
                self.open_import_kind(SourceKind::Csv);
                self.prompt_import_file();
            }
            MenuAction::ImportTsv => {
                self.open_import_tsv();
                self.prompt_import_file();
            }
            MenuAction::ImportJson => {
                self.open_import_kind(SourceKind::Json);
                self.prompt_import_file();
            }
            MenuAction::ImportExcel => {
                self.open_import_kind(SourceKind::Excel);
                self.prompt_import_file();
            }
            MenuAction::ImportSql => self.open_sql_dump(),
            MenuAction::OpenImportJob => self.open_saved_import_job(),
            MenuAction::SaveImportJob => self.save_current_import_job(),
            MenuAction::Close => self.close_file(),
            MenuAction::Undo => {
                if self.is_text_focused() {
                    self.ctx.input_mut(|i| {
                        i.events.push(egui::Event::Key {
                            key: egui::Key::Z,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::COMMAND,
                        });
                    });
                } else if self.screen == Screen::Workspace && !self.is_modal_open() {
                    self.undo_pending_edits();
                }
            }
            MenuAction::Redo => {
                if self.is_text_focused() {
                    self.ctx.input_mut(|i| {
                        i.events.push(egui::Event::Key {
                            key: egui::Key::Z,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        });
                    });
                } else if self.screen == Screen::Workspace && !self.is_modal_open() {
                    self.redo_pending_edits();
                }
            }
            MenuAction::Commit => {
                if self.screen == Screen::Workspace && !self.is_modal_open() {
                    self.commit_or_save_query();
                }
            }
            MenuAction::Discard => {
                if self.screen == Screen::Workspace && !self.is_modal_open() {
                    self.discard_table_edits();
                }
            }
            MenuAction::Preview => {
                if self.screen == Screen::Workspace && !self.is_modal_open() {
                    self.toggle_quick_look();
                }
            }
            MenuAction::AddRow => {
                if self.screen == Screen::Workspace && !self.is_modal_open() {
                    self.stage_insert_row();
                }
            }
            MenuAction::Duplicate => {
                if self.screen == Screen::Workspace && !self.is_modal_open() {
                    self.duplicate_selected_rows();
                }
            }
            MenuAction::Cut => {
                if self.is_text_focused() {
                    let has_event = self
                        .ctx
                        .input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Cut)));
                    if !has_event {
                        self.ctx.input_mut(|i| i.events.push(egui::Event::Cut));
                    }
                } else if self.screen == Screen::Workspace && !self.is_modal_open() {
                    self.cut_selection();
                }
            }
            MenuAction::Copy | MenuAction::CopyCells => {
                if self.is_text_focused() {
                    let has_event = self
                        .ctx
                        .input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)));
                    if !has_event {
                        self.ctx.input_mut(|i| i.events.push(egui::Event::Copy));
                    }
                } else if self.screen == Screen::Workspace
                    && !self.is_modal_open()
                    && self.active_grid_index().is_some()
                {
                    if matches!(action, MenuAction::CopyCells) {
                        self.copy_selected_cells();
                    } else {
                        self.copy_selected_tsv();
                    }
                }
            }
            MenuAction::CopyCsv => {
                if self.screen == Screen::Workspace
                    && !self.is_modal_open()
                    && self.active_grid_index().is_some()
                {
                    self.copy_selected_csv();
                }
            }
            MenuAction::CopySql => {
                if self.screen == Screen::Workspace
                    && !self.is_modal_open()
                    && self.active_grid_index().is_some()
                {
                    self.copy_selected_sql();
                }
            }
            MenuAction::Paste | MenuAction::PasteCells => {
                if self.is_text_focused() {
                    let has_event = self.ctx.input(|i| {
                        i.events.iter().any(|e| matches!(e, egui::Event::Paste(_)))
                    });
                    if !has_event {
                        if let Some(text) = crate::edit_keys::read_clipboard(&self.ctx) {
                            self.ctx.input_mut(|i| i.events.push(egui::Event::Paste(text)));
                        }
                    }
                } else if self.screen == Screen::Workspace
                    && !self.is_modal_open()
                    && self.active_table_index().is_some()
                {
                    self.paste_rows();
                }
            }
            MenuAction::Delete => {
                if self.is_text_focused() {
                    crate::edit_keys::arm(&self.ctx);
                } else if self.screen == Screen::Workspace && !self.is_modal_open() {
                    self.command_backspace();
                }
            }
            MenuAction::SelectAll => {
                if self.is_text_focused() {
                    self.ctx.input_mut(|i| {
                        i.events.push(egui::Event::Key {
                            key: egui::Key::A,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::COMMAND,
                        });
                    });
                } else if self.screen == Screen::Workspace
                    && !self.is_modal_open()
                    && self.active_table_index().is_some()
                {
                    self.select_all_rows();
                }
            }
            MenuAction::LineComment => self.toggle_line_comment(),
            MenuAction::BlockComment => self.toggle_block_comment(),
            MenuAction::FontUp => self.bump_zoom(1.0),
            MenuAction::FontDown => self.bump_zoom(-1.0),
            MenuAction::Find => {
                if let Some(idx) = self.active_table_index() {
                    self.tabs[idx].quick_find_open = !self.tabs[idx].quick_find_open;
                } else {
                    self.open_sql_find();
                }
            }
            MenuAction::FindReplace => self.open_sql_replace(),
            MenuAction::FindNext => self.find_in_sql(true),
            MenuAction::FindPrev => self.find_in_sql(false),
            MenuAction::FindItems => self.focus_items(),
            MenuAction::OpenAnything => self.open_anything_palette(),
            MenuAction::ToggleLeft => {
                self.show_sidebar = !self.show_sidebar;
                self.persist_chrome();
            }
            MenuAction::ToggleRight => {
                self.show_inspector = !self.show_inspector;
                self.persist_chrome();
            }
            MenuAction::ToggleBottom => {
                self.show_log = !self.show_log;
                self.persist_chrome();
                self.push_toast(if self.show_log {
                    "Bottom sidebar is on."
                } else {
                    "Bottom sidebar is off."
                });
            }
            MenuAction::ToggleResults => {
                self.show_results = !self.show_results;
                self.push_toast(if self.show_results {
                    "Query results are on."
                } else {
                    "Query results are off."
                });
            }
            MenuAction::FullScreen => {
                self.fullscreen = !self.fullscreen;
                self.ctx
                    .send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
            }
            MenuAction::NewConnection => self.begin_new_connection(),
            MenuAction::EditConnection => {
                if let Some(id) = self.focus_id() {
                    self.edit_connection(id);
                } else {
                    self.push_toast("Select a connection to edit.");
                }
            }
            MenuAction::OpenDatabase => {
                if let Some(id) = self.focus_id() {
                    if self.is_connected(id) {
                        self.screen = Screen::Workspace;
                        self.focus_items();
                    } else {
                        self.connect_id(id);
                    }
                } else {
                    self.screen = Screen::Welcome;
                    self.push_toast("Choose a connection.");
                }
            }
            MenuAction::RunCurrent => {
                if let Some(index) = self.active_query_index() {
                    self.run_query(index);
                } else if let Some(index) = self.active_table_index() {
                    self.reload_table(index);
                    self.push_toast("Reloaded the table.");
                } else {
                    self.push_toast("Open an SQL Query tab to run a query.");
                }
            }
            MenuAction::RunAll => {
                if let Some(index) = self.active_query_index() {
                    self.run_all_queries(index);
                } else {
                    self.push_toast("Open an SQL Query tab to run queries.");
                }
            }
            MenuAction::Encoding => self.open_encoding_view(),
            MenuAction::ReloadWorkspace => self.reload_workspace(),
            MenuAction::ReloadTab => self.reload_current_tab(),
            MenuAction::Reconnect => self.reconnect_focused(),
            MenuAction::Disconnect => {
                if let Some(id) = self.focus_id() {
                    if self.is_connected(id) {
                        self.disconnect_id(id);
                        self.push_toast("Disconnecting…");
                    } else {
                        self.push_toast("No open connection to disconnect.");
                    }
                } else {
                    self.push_toast("No open connection to disconnect.");
                }
            }
            MenuAction::CloseTab => {
                if self.tabs.is_empty() {
                    self.push_toast("No tab to close.");
                } else {
                    let index = self.active_tab.min(self.tabs.len() - 1);
                    self.close_tab(index);
                }
            }
            MenuAction::CloseAllTabs => {
                if self.tabs.is_empty() {
                    self.push_toast("No tabs to close.");
                } else {
                    self.close_all_tabs();
                }
            }
            MenuAction::ShowData => self.set_table_mode(TableMode::Data),
            MenuAction::ShowStructure => self.set_table_mode(TableMode::Structure),
            MenuAction::NextPane => self.cycle_pane(1),
            MenuAction::PrevPane => self.cycle_pane(-1),
            MenuAction::Back => self.go_back(),
            MenuAction::Forward => self.go_forward(),
            MenuAction::NextTab => self.cycle_tab(1),
            MenuAction::PrevTab => self.cycle_tab(-1),
            MenuAction::SelectTab(index) => {
                if index < self.tabs.len() {
                    self.active_tab = index;
                    self.screen = Screen::Workspace;
                } else {
                    self.push_toast(format!("Tab {} is not open.", index + 1));
                }
            }
            MenuAction::SplitRight => self.split_pane(super::panes::PaneAxis::Horizontal),
            MenuAction::SplitDown => self.split_pane(super::panes::PaneAxis::Vertical),
            MenuAction::ClosePane => self.close_active_pane(),
            MenuAction::UnsplitAll => self.unsplit_all(),
            MenuAction::Settings => {
                self.settings_open = true;
            }
            MenuAction::Shortcuts => {
                self.show_shortcuts = true;
            }
        }
    }

    fn commit_or_save_query(&mut self) {
        if let Some(index) = self.active_query_index() {
            let path = self.tabs[index].file_path.clone();
            if ctrl_s_writes_file(true, path.as_deref()) {
                self.write_query_file(index, path.as_deref().unwrap_or(""));
                return;
            }
        }
        self.commit_table_edits();
    }

    fn write_query_file(&mut self, index: usize, path: &str) {
        let sql = self.tabs.get(index).map(|tab| tab.sql.clone()).unwrap_or_default();
        match std::fs::write(path, sql) {
            Ok(()) => self.push_toast(format!("Saved {path}")),
            Err(err) => self.push_toast(format!("Save failed: {err}")),
        }
    }

    pub(super) fn take_modal_keys(&mut self) -> ModalConfirm {
        let keys = ModalKeys {
            path_prompt: self.path_prompt.is_some(),
            save_as: self.save_as_open,
            export: self.export_dialog.is_some(),
            export_busy: self.export_dialog.as_ref().is_some_and(|dialog| dialog.busy),
            escape: self.ctx.input(|input| input.key_pressed(Key::Escape)),
            enter: self.ctx.input(|input| input.key_pressed(Key::Enter)),
        };
        let action = modal_key_action(keys);
        if action.close_path_prompt {
            consume_escape(&self.ctx);
            self.path_prompt = None;
        }
        if action.close_save_as {
            consume_escape(&self.ctx);
            self.save_as_open = false;
        }
        if action.close_export {
            consume_escape(&self.ctx);
            self.export_dialog = None;
        }
        if action.confirm != ModalConfirm::None {
            self.ctx
                .input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        }
        action.confirm
    }

    pub(super) fn apply_modal_enter(&mut self, confirm: ModalConfirm) {
        match confirm {
            ModalConfirm::None => {}
            ModalConfirm::SaveAs => {
                if self.save_as_open {
                    self.write_save_as();
                }
            }
            ModalConfirm::Export => {
                if self
                    .export_dialog
                    .as_ref()
                    .is_some_and(|dialog| !dialog.busy)
                {
                    self.begin_export();
                }
            }
        }
    }

    pub(super) fn request_menu_dismiss(&mut self) {
        self.dismiss_context_menus = true;
    }

    pub(super) fn dismiss_blocked_context_menus(&mut self) {
        let close = context_menu_should_close(MenuDismiss {
            path_prompt: self.path_prompt.is_some(),
            save_as: self.save_as_open,
            export: self.export_dialog.is_some(),
            sql_dump: self.dump_import.is_some(),
            settings: self.settings_open,
            destructive: self.destructive.is_some(),
            rename_dialog: self.rename_dialog.is_some(),
            clone_dialog: self.clone_dialog.is_some(),
            open_anything: self.open_anything.is_some(),
            import_error: self.import_error_is_open(),
            dismiss_requested: self.dismiss_context_menus,
        });
        if close {
            egui::Popup::close_all(&self.ctx);
            self.dismiss_context_menus = false;
        }
    }

    pub(super) fn open_save_as(&mut self) {
        let Some(index) = self.active_query_index() else {
            self.push_toast("Save As writes the SQL in the active query tab.");
            return;
        };
        let title = self.tabs[index].title.replace(' ', "_");
        self.save_as_path = format!("/tmp/{title}.sql");
        self.save_as_open = true;
    }

    pub(super) fn show_save_as_dialog(&mut self) {
        if !self.save_as_open {
            return;
        }
        if consume_escape(&self.ctx) {
            self.save_as_open = false;
            return;
        }
        let mut open = true;
        let mut save = false;
        let mut browse = false;
        let mut path = self.save_as_path.clone();
        let ctx = self.ctx.clone();
        egui::Window::new("Save As")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .show(&ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label("Save the SQL in this query tab.");
                ui.add(
                    egui::TextEdit::singleline(&mut path)
                        .desired_width(400.0)
                        .id_salt("save-as-path"),
                );
                ui.horizontal(|ui| {
                    if ui.button("Browse…").clicked() {
                        browse = true;
                    }
                    if ui.button("Save").clicked() {
                        save = true;
                    }
                });
            });
        self.save_as_path = path;
        if browse {
            self.prompt_for(super::path_prompt::PathPurpose::SaveAsBrowse);
        }
        if !open {
            self.save_as_open = false;
            return;
        }
        if save {
            self.write_save_as();
        }
    }

    fn write_save_as(&mut self) {
        let Some(index) = self.active_query_index() else {
            self.push_toast("Save As writes the SQL in the active query tab.");
            self.save_as_open = false;
            return;
        };
        let sql = self.tabs[index].sql.clone();
        let path = self.save_as_path.trim().to_string();
        if path.is_empty() {
            self.push_toast("Choose a file path.");
            return;
        }
        if let Some(name) = std::path::Path::new(&path)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
        {
            self.tabs[index].title = name.to_string();
        }
        self.tabs[index].file_path = Some(path.clone());
        match std::fs::write(&path, sql) {
            Ok(()) => {
                self.save_as_open = false;
                self.push_toast(format!("Saved {path}"));
            }
            Err(err) => self.push_toast(format!("Save failed: {err}")),
        }
    }

    pub(super) fn show_settings_dialog(&mut self) {
        if !self.settings_open {
            return;
        }
        if consume_escape(&self.ctx) {
            self.settings_open = false;
            return;
        }
        let mut open = true;
        let mut theme = self.store.theme();
        let mut read_only = self.read_only;
        let ctx = self.ctx.clone();
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 24.0))
            .show(&ctx, |ui| {
                ui.set_min_width(320.0);
                ui.label("Theme");
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut theme, tablex_core::ThemePreference::Dark, "Dark");
                    ui.selectable_value(&mut theme, tablex_core::ThemePreference::Light, "Light");
                });
                ui.add_space(8.0);
                ui.checkbox(&mut read_only, "Read-only (block changes)");
            });
        if theme != self.store.theme() {
            self.set_theme(theme);
        }
        if read_only != self.read_only {
            self.read_only = read_only;
            self.push_toast(if read_only {
                "Read-only is on. Changes are blocked."
            } else {
                "Read-only is off."
            });
        }
        self.settings_open = open;
    }

    pub(super) fn toggle_quick_look(&mut self) {
        self.show_inspector = !self.show_inspector;
        self.persist_chrome();
        self.push_toast(if self.show_inspector {
            "Quick Look is on."
        } else {
            "Quick Look is off."
        });
    }

    pub(super) fn show_metrics(&mut self) {
        let Some(tab) = self.tabs.get(self.active_tab) else {
            self.push_toast("No query has run yet.");
            return;
        };
        let rows = tab.result.as_ref().map(|set| set.rows.len()).unwrap_or(0);
        let elapsed = tab
            .elapsed_ms
            .map(|ms| format!("{ms} ms"))
            .unwrap_or_else(|| "n/a".into());
        let detail = if tab.message.is_empty() {
            format!("Last result: {rows} rows in {elapsed}.")
        } else {
            format!("Last result: {rows} rows in {elapsed}. {}", tab.message)
        };
        self.push_toast(detail);
    }

    pub(super) fn show_workspace_overview(&mut self) {
        let Some(connection_id) = self.focus_id() else {
            self.push_toast("Connect to a database to see the workspace.");
            return;
        };
        let name = self
            .store
            .get(connection_id)
            .map(|config| config.name.clone())
            .unwrap_or_else(|| "Connection".into());
        let tables = self
            .live
            .get(&connection_id)
            .map(|live| {
                live.schemas
                    .iter()
                    .map(|schema| {
                        schema
                            .relations
                            .as_ref()
                            .map(|relations| relations.len())
                            .unwrap_or(0)
                    })
                    .sum::<usize>()
            })
            .unwrap_or(0);
        let open_tabs = self.tabs.len();
        self.push_toast(format!(
            "{name}: {tables} tables or views loaded, {open_tabs} open tabs."
        ));
    }

    pub(super) fn cut_selection(&mut self) {
        let text_focused = self.ctx.egui_wants_keyboard_input();
        if !text_focused {
            let table = self.active_table_index().is_some_and(|index| {
                let id = self.tabs[index].id;
                self.selected_rows
                    .get(&id)
                    .is_some_and(|rows| !rows.is_empty())
                    && self.tabs[index].mode == TableMode::Data
            });
            if table {
                self.copy_selected_tsv();
                self.stage_delete_selected();
                self.push_toast("Cut rows. Commit to delete them.");
                return;
            }
        }
        let Some(index) = self.active_query_index() else {
            self.push_toast("Nothing to cut.");
            return;
        };
        self.cut_sql_line(index);
    }

    fn cut_sql_line(&mut self, index: usize) {
        let sql = self.tabs[index].sql.clone();
        let cursor = self.tabs[index].cursor.min(sql.chars().count());
        let byte = char_byte(&sql, cursor);
        let line_start = sql[..byte].rfind('\n').map(|at| at + 1).unwrap_or(0);
        let line_end = sql[byte..]
            .find('\n')
            .map(|offset| byte + offset)
            .unwrap_or(sql.len());
        let mut line = sql[line_start..line_end].to_string();
        if line.ends_with('\r') {
            line.pop();
        }
        self.ctx.copy_text(line.clone());
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            let _ = clipboard.set_text(line);
        }
        let mut next = String::new();
        next.push_str(&sql[..line_start]);
        let rest = if line_end < sql.len() && sql[line_end..].starts_with('\n') {
            &sql[line_end + 1..]
        } else {
            &sql[line_end..]
        };
        next.push_str(rest);
        let new_cursor = sql[..line_start].chars().count();
        self.tabs[index].sql = next;
        self.tabs[index].cursor = new_cursor;
        self.find_jump = Some((new_cursor, new_cursor));
        self.push_toast("Cut the current line.");
    }

    fn toggle_block_comment(&mut self) {
        let Some(index) = self.active_query_index() else {
            self.push_toast("Block comments apply to an SQL Query tab.");
            return;
        };
        let sql = self.tabs[index].sql.clone();
        let cursor = self.tabs[index].cursor.min(sql.chars().count());
        let byte = char_byte(&sql, cursor);
        let line_start = sql[..byte].rfind('\n').map(|at| at + 1).unwrap_or(0);
        let line_end = sql[byte..]
            .find('\n')
            .map(|offset| byte + offset)
            .unwrap_or(sql.len());
        let line = &sql[line_start..line_end];
        let trimmed = line.trim();
        let replacement = if let Some(body) = trimmed
            .strip_prefix("/*")
            .and_then(|rest| rest.strip_suffix("*/"))
        {
            body.trim().to_string()
        } else {
            format!("/* {trimmed} */")
        };
        let mut next = String::new();
        next.push_str(&sql[..line_start]);
        next.push_str(&replacement);
        next.push_str(&sql[line_end..]);
        let new_cursor = sql[..line_start].chars().count() + replacement.chars().count();
        self.tabs[index].sql = next;
        self.tabs[index].cursor = new_cursor.min(self.tabs[index].sql.chars().count());
        self.find_jump = Some((self.tabs[index].cursor, self.tabs[index].cursor));
    }

    pub(super) fn note_navigation(&mut self, connection_id: Uuid, schema: &str, table: &str) {
        if self.nav_suppress {
            return;
        }
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if tab.kind == TabKind::Table
                && tab.connection_id == Some(connection_id)
                && tab.schema == schema
                && tab.table == table
            {
                return;
            }
            if tab.kind == TabKind::Table {
                if let Some(current_id) = tab.connection_id {
                    self.nav_back.push(super::NavPlace {
                        connection_id: current_id,
                        schema: tab.schema.clone(),
                        table: tab.table.clone(),
                    });
                    if self.nav_back.len() > 50 {
                        self.nav_back.remove(0);
                    }
                }
            }
        }
        self.nav_forward.clear();
    }

    fn go_back(&mut self) {
        self.travel_history(true);
    }

    fn go_forward(&mut self) {
        self.travel_history(false);
    }

    fn travel_history(&mut self, back: bool) {
        let place = if back {
            self.nav_back.pop()
        } else {
            self.nav_forward.pop()
        };
        let Some(place) = place else {
            self.push_toast(if back {
                "Nothing to go back to."
            } else {
                "Nothing to go forward to."
            });
            return;
        };
        if let Some(tab) = self.tabs.get(self.active_tab) {
            if tab.kind == TabKind::Table {
                if let Some(connection_id) = tab.connection_id {
                    let current = super::NavPlace {
                        connection_id,
                        schema: tab.schema.clone(),
                        table: tab.table.clone(),
                    };
                    if back {
                        self.nav_forward.push(current);
                    } else {
                        self.nav_back.push(current);
                    }
                }
            }
        }
        self.nav_suppress = true;
        let schema = place.schema.clone();
        let table = place.table.clone();
        self.open_table(place.connection_id, &schema, &table);
        self.nav_suppress = false;
        self.push_toast(format!("Opened {table}."));
    }

    fn close_file(&mut self) {
        if self.screen == Screen::Workspace && !self.tabs.is_empty() {
            let index = self.active_tab.min(self.tabs.len() - 1);
            self.close_tab(index);
            return;
        }
        if self.screen != Screen::Welcome {
            self.screen = Screen::Welcome;
            return;
        }
        self.push_toast("Nothing to close.");
    }

    fn focus_items(&mut self) {
        self.screen = Screen::Workspace;
        if !self.show_sidebar {
            self.show_sidebar = true;
            self.persist_chrome();
        }
        self.sidebar_tab = super::SidebarTab::Items;
        self.focus_item_search = true;
        self.item_nav = 0;
        self.item_nav_follow = true;
    }

    fn bump_zoom(&mut self, steps: f32) {
        self.ui_zoom = (self.ui_zoom + steps * 0.1).clamp(0.8, 1.6);
        self.ctx.set_zoom_factor(self.ui_zoom);
        self.push_toast(format!("Font size {:.0}%.", self.ui_zoom * 100.0));
    }

    fn toggle_line_comment(&mut self) {
        let Some(index) = self.active_query_index() else {
            self.push_toast("Line comments apply to an SQL Query tab.");
            return;
        };
        let sql = self.tabs[index].sql.clone();
        let cursor = self.tabs[index].cursor.min(sql.len());
        let line_start = sql[..cursor].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_end = sql[cursor..]
            .find('\n')
            .map(|offset| cursor + offset)
            .unwrap_or(sql.len());
        let line = &sql[line_start..line_end];
        let indent = line.len() - line.trim_start().len();
        let body = &line[indent..];
        let (replacement, shift) = if let Some(rest) = body.strip_prefix("--") {
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            (
                format!("{}{rest}", &line[..indent]),
                rest.len() as isize - body.len() as isize,
            )
        } else {
            (format!("{}-- {body}", &line[..indent]), 3)
        };
        let mut next = String::new();
        next.push_str(&sql[..line_start]);
        next.push_str(&replacement);
        next.push_str(&sql[line_end..]);
        let new_cursor = (cursor as isize + shift).max(line_start as isize) as usize;
        self.tabs[index].sql = next;
        self.tabs[index].cursor = new_cursor.min(self.tabs[index].sql.len());
    }

    fn toggle_filters(&mut self) {
        let Some(index) = self.active_table_index() else {
            return;
        };
        self.tabs[index].filters_open = !self.tabs[index].filters_open;
        self.ensure_filter_row(index);
        self.screen = Screen::Workspace;
    }

    fn toggle_columns(&mut self) {
        let Some(index) = self.active_table_index() else {
            return;
        };
        let open = !self.tabs[index].columns_open;
        self.tabs[index].columns_open = open;
        if open {
            self.tabs[index].column_draft = self.tabs[index].hidden_columns.clone();
        }
        self.screen = Screen::Workspace;
    }

    fn set_table_mode(&mut self, mode: TableMode) {
        let Some(index) = self.active_table_index() else {
            self.push_toast("Open a table tab first.");
            return;
        };
        let previous = self.tabs[index].mode;
        if previous != mode {
            if previous == TableMode::Data && mode != TableMode::Data {
                self.flush_grid_edit();
                self.stash_data_edits(index);
            }
            self.tabs[index].mode = mode;
            if mode == TableMode::Data && previous != TableMode::Data {
                self.tabs[index].restore_held = self.tabs[index].held_edits.is_some();
            }
            self.reload_table(index);
        }
        self.screen = Screen::Workspace;
    }

    fn reload_current_tab(&mut self) {
        let Some(index) = self.active_index() else {
            self.push_toast("Nothing to reload.");
            return;
        };
        match self.tabs[index].kind {
            TabKind::Table => self.reload_table(index),
            TabKind::Diagram => self.open_diagram(),
            TabKind::Query => self.run_query(index),
        }
    }

    fn reload_workspace(&mut self) {
        if let Some(id) = self.focus_id() {
            if self.is_connected(id) {
                if let Some(live) = self.live.get_mut(&id) {
                    for node in &mut live.schemas {
                        node.relations = None;
                        node.loading = false;
                        node.error = None;
                    }
                }
                self.log_schema_list(id);
                self.engine.refresh_schemas(id);
                self.request_tick();
            }
        }
        if self.active_index().is_some() {
            self.reload_current_tab();
        }
        self.push_toast("Reloading the workspace.");
    }

    fn reconnect_focused(&mut self) {
        let Some(id) = self.focus_id() else {
            self.push_toast("Select a connection to reconnect.");
            return;
        };
        self.live.remove(&id);
        self.disconnect_id(id);
        self.connect_id(id);
        self.push_toast("Reconnecting…");
    }

    fn cycle_tab(&mut self, delta: isize) {
        if self.tabs.is_empty() {
            self.push_toast("No tabs are open.");
            return;
        }
        let len = self.tabs.len() as isize;
        let next = (self.active_tab as isize + delta).rem_euclid(len) as usize;
        self.active_tab = next;
        self.screen = Screen::Workspace;
    }

    fn active_index(&self) -> Option<usize> {
        if self.tabs.is_empty() {
            None
        } else {
            Some(self.active_tab.min(self.tabs.len() - 1))
        }
    }

    pub(super) fn active_table_index(&self) -> Option<usize> {
        let index = self.active_index()?;
        (self.tabs[index].kind == TabKind::Table).then_some(index)
    }

    /// Any active tab that currently shows a data grid (Table or Query results).
    pub(super) fn active_grid_index(&self) -> Option<usize> {
        let index = self.active_index()?;
        let tab = &self.tabs[index];
        (tab.kind == TabKind::Table || tab.result.is_some()).then_some(index)
    }

    pub(super) fn active_query_index(&self) -> Option<usize> {
        let index = self.active_index()?;
        (self.tabs[index].kind == TabKind::Query).then_some(index)
    }
}

fn table_grid_shape(tab: &super::Tab) -> Option<(usize, usize)> {
    let result = tab.result.as_ref()?;
    let n_cols = result.columns.len();
    if n_cols == 0 {
        return None;
    }
    let mut n_rows = result.rows.len();
    if tab.mode == super::TableMode::Data {
        n_rows += tab.pending_inserts.len();
    }
    (n_rows > 0).then_some((n_rows, n_cols))
}

fn char_byte(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map(|(index, _)| index)
        .unwrap_or(text.len())
}

fn render_nodes(
    ui: &mut egui::Ui,
    nodes: &[super::menu_model::MenuNode],
    action: &mut Option<MenuAction>,
) {
    use super::menu_model::MenuNode;
    for node in nodes {
        match node {
            MenuNode::Separator => {
                ui.separator();
            }
            MenuNode::System(_) => {}
            MenuNode::Submenu { label, items } => {
                ui.menu_button(label, |ui| {
                    ui.set_min_width(220.0);
                    render_nodes(ui, items, action);
                });
            }
            MenuNode::Item {
                label,
                shortcut,
                action: next,
                enabled,
                checked,
            } => {
                let text = if *checked {
                    format!("✓  {label}")
                } else {
                    label.clone()
                };
                let mut button = egui::Button::new(text);
                if let Some(shortcut) = shortcut {
                    button = button.shortcut_text(ui.ctx().format_shortcut(shortcut));
                }
                if ui.add_enabled(*enabled, button).clicked() {
                    *action = Some(next.clone());
                    ui.close();
                }
            }
        }
    }
}

/// Consume every matching key-down. Returns true only when one of them was
/// the original press, not a key-repeat.
pub(super) fn consume_initial_press(ctx: &egui::Context, shortcut: KeyboardShortcut) -> bool {
    let mut fresh = false;
    ctx.input_mut(|input| {
        input.events.retain(|event| match event {
            egui::Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } if *key == shortcut.logical_key
                && modifiers.matches_logically(shortcut.modifiers) =>
            {
                fresh |= !*repeat;
                false
            }
            _ => true,
        });
    });
    fresh
}

pub(super) fn cmd(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND, key)
}

pub(super) fn cmd_shift(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, key)
}

pub(super) fn cmd_alt(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::ALT, key)
}

pub(super) fn bare(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::NONE, key)
}

pub(super) fn bare_ctrl(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::CTRL, key)
}

/// Control+Command on macOS. Ctrl+Alt+Shift elsewhere, so it does not match a plain Ctrl chord.
pub(super) fn ctrl_cmd(key: Key) -> KeyboardShortcut {
    let mods = if cfg!(target_os = "macos") {
        Modifiers::CTRL | Modifiers::COMMAND
    } else {
        Modifiers::ALT | Modifiers::SHIFT | Modifiers::COMMAND
    };
    KeyboardShortcut::new(mods, key)
}

/// Dialogs do not close on Escape unless a caller consumes it. Filter panels
/// take the key first, while a table filter row is open.
pub(super) fn consume_escape(ctx: &egui::Context) -> bool {
    ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
}

/// What Enter should do after the dialog's text fields have accepted this frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum ModalConfirm {
    None,
    SaveAs,
    Export,
}

/// Which dialog layer is up. The path prompt sits on top of Export and Save As.
#[derive(Clone, Copy, Debug)]
pub(super) struct ModalKeys {
    pub path_prompt: bool,
    pub save_as: bool,
    pub export: bool,
    pub export_busy: bool,
    pub escape: bool,
    pub enter: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct ModalKeyAction {
    pub close_path_prompt: bool,
    pub close_save_as: bool,
    pub close_export: bool,
    pub confirm: ModalConfirm,
}

/// Enter confirms the top dialog. Escape closes it and does not also confirm.
/// A path prompt on top of Export or Save As keeps Enter for itself.
pub(super) fn modal_key_action(keys: ModalKeys) -> ModalKeyAction {
    if keys.path_prompt {
        return ModalKeyAction {
            close_path_prompt: keys.escape,
            close_save_as: false,
            close_export: false,
            confirm: ModalConfirm::None,
        };
    }
    if keys.save_as {
        return ModalKeyAction {
            close_path_prompt: false,
            close_save_as: keys.escape,
            close_export: false,
            confirm: if !keys.escape && keys.enter {
                ModalConfirm::SaveAs
            } else {
                ModalConfirm::None
            },
        };
    }
    if keys.export {
        return ModalKeyAction {
            close_path_prompt: false,
            close_save_as: false,
            close_export: keys.escape,
            confirm: if !keys.escape && !keys.export_busy && keys.enter {
                ModalConfirm::Export
            } else {
                ModalConfirm::None
            },
        };
    }
    ModalKeyAction {
        close_path_prompt: false,
        close_save_as: false,
        close_export: false,
        confirm: ModalConfirm::None,
    }
}

/// A context menu should not stay painted across a modal or a finished import.
#[derive(Clone, Copy, Debug)]
pub(super) struct MenuDismiss {
    pub path_prompt: bool,
    pub save_as: bool,
    pub export: bool,
    pub sql_dump: bool,
    pub settings: bool,
    pub destructive: bool,
    pub rename_dialog: bool,
    pub clone_dialog: bool,
    pub open_anything: bool,
    pub import_error: bool,
    pub dismiss_requested: bool,
}

pub(super) fn context_menu_should_close(layer: MenuDismiss) -> bool {
    layer.path_prompt
        || layer.save_as
        || layer.export
        || layer.sql_dump
        || layer.settings
        || layer.destructive
        || layer.rename_dialog
        || layer.clone_dialog
        || layer.open_anything
        || layer.import_error
        || layer.dismiss_requested
}

/// Ctrl/Cmd+S writes a script that has a path. Anything else stays a table commit.
pub(super) fn ctrl_s_writes_file(query_tab: bool, file_path: Option<&str>) -> bool {
    query_tab && file_path.is_some_and(|path| !path.trim().is_empty())
}

pub(super) fn fullscreen_shortcut() -> KeyboardShortcut {
    if cfg!(target_os = "macos") {
        KeyboardShortcut::new(Modifiers::CTRL | Modifiers::COMMAND, Key::F)
    } else {
        KeyboardShortcut::new(Modifiers::NONE, Key::F11)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        consume_initial_press, context_menu_should_close, ctrl_s_writes_file, modal_key_action,
        MenuDismiss, ModalConfirm, ModalKeys,
    };
    use eframe::egui::{Context, Event, Key, KeyboardShortcut, Modifiers};

    fn press(repeat: bool) -> Event {
        Event::Key {
            key: Key::S,
            physical_key: None,
            pressed: true,
            repeat,
            modifiers: Modifiers::COMMAND,
        }
    }

    #[test]
    fn ctrl_s_repeat_does_not_count_as_another_commit() {
        let ctx = Context::default();
        let shortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
        ctx.input_mut(|input| input.events.push(press(true)));
        assert!(
            !consume_initial_press(&ctx, shortcut),
            "a repeated Ctrl+S counted as a new commit"
        );
        ctx.input_mut(|input| {
            input.events.push(press(true));
            input.events.push(press(false));
        });
        assert!(
            consume_initial_press(&ctx, shortcut),
            "the original Ctrl+S press was ignored"
        );
        assert!(
            !consume_initial_press(&ctx, shortcut),
            "Ctrl+S was still pending after it was handled"
        );
    }

    #[test]
    fn enter_confirms_export_and_save_as_and_escape_closes_them() {
        let save = modal_key_action(ModalKeys {
            path_prompt: false,
            save_as: true,
            export: false,
            export_busy: false,
            escape: false,
            enter: true,
        });
        assert_eq!(save.confirm, ModalConfirm::SaveAs);
        assert!(!save.close_save_as);
        let save_escape = modal_key_action(ModalKeys {
            path_prompt: false,
            save_as: true,
            export: true,
            export_busy: false,
            escape: true,
            enter: true,
        });
        assert!(save_escape.close_save_as);
        assert_eq!(save_escape.confirm, ModalConfirm::None);
        assert!(!save_escape.close_export);
        let export = modal_key_action(ModalKeys {
            path_prompt: false,
            save_as: false,
            export: true,
            export_busy: false,
            escape: false,
            enter: true,
        });
        assert_eq!(export.confirm, ModalConfirm::Export);
        let busy = modal_key_action(ModalKeys {
            path_prompt: false,
            save_as: false,
            export: true,
            export_busy: true,
            escape: false,
            enter: true,
        });
        assert_eq!(busy.confirm, ModalConfirm::None);
        let export_escape = modal_key_action(ModalKeys {
            path_prompt: false,
            save_as: false,
            export: true,
            export_busy: true,
            escape: true,
            enter: false,
        });
        assert!(export_escape.close_export);
        let prompt = modal_key_action(ModalKeys {
            path_prompt: true,
            save_as: true,
            export: true,
            export_busy: false,
            escape: false,
            enter: true,
        });
        assert_eq!(prompt.confirm, ModalConfirm::None);
        assert!(!prompt.close_save_as);
        let prompt_escape = modal_key_action(ModalKeys {
            path_prompt: true,
            save_as: true,
            export: false,
            export_busy: false,
            escape: true,
            enter: false,
        });
        assert!(prompt_escape.close_path_prompt);
        assert!(!prompt_escape.close_save_as);
    }

    #[test]
    fn a_modal_or_finished_import_closes_context_menus() {
        let clear = MenuDismiss {
            path_prompt: false,
            save_as: false,
            export: false,
            sql_dump: false,
            settings: false,
            destructive: false,
            rename_dialog: false,
            clone_dialog: false,
            open_anything: false,
            import_error: false,
            dismiss_requested: false,
        };
        assert!(!context_menu_should_close(clear));
        assert!(context_menu_should_close(MenuDismiss {
            sql_dump: true,
            ..clear
        }));
        assert!(context_menu_should_close(MenuDismiss {
            dismiss_requested: true,
            ..clear
        }));
        assert!(context_menu_should_close(MenuDismiss {
            export: true,
            ..clear
        }));
        assert!(context_menu_should_close(MenuDismiss {
            save_as: true,
            ..clear
        }));
    }

    #[test]
    fn ctrl_s_writes_a_bound_sql_script() {
        assert!(ctrl_s_writes_file(true, Some("/tmp/o.sql")));
        assert!(!ctrl_s_writes_file(true, None));
        assert!(!ctrl_s_writes_file(true, Some("  ")));
        assert!(!ctrl_s_writes_file(false, Some("/tmp/o.sql")));
    }

    #[test]
    fn paste_routes_to_text_field_when_focused() {
        let mut app = crate::app::TableXApp::for_test(Context::default());
        let edit_id = eframe::egui::Id::unique("test-edit-field");
        app.ctx.memory_mut(|mem| mem.request_focus(edit_id));
        assert!(app.is_text_focused());

        // Triggering MenuAction::Paste while a text field has focus pushes Event::Paste
        // instead of invoking table row paste.
        crate::edit_keys::mock_clipboard(&app.ctx, "test-username");
        app.apply_menu(super::MenuAction::Paste);

        let paste_event = app.ctx.input(|i| {
            i.events.iter().any(|e| matches!(e, eframe::egui::Event::Paste(_)))
        });
        assert!(paste_event, "Event::Paste should be queued for the focused text field");
        // No toast should say "Pasted 1 row" or "Open a table"
        assert!(
            !app.toast.contains("Pasted 1 row"),
            "table paste toast should not be shown when editing text: {}",
            app.toast
        );
    }

    #[test]
    fn paste_does_not_affect_background_tables_on_welcome_screen() {
        let mut app = crate::app::TableXApp::for_test(Context::default());
        app.screen = crate::app::Screen::Welcome;
        app.show_form = true;
        assert!(app.is_modal_open());

        // Pasting while connection form is open must not paste into any background table
        app.apply_menu(super::MenuAction::Paste);
        assert!(
            !app.toast.contains("Pasted 1 row"),
            "table paste must not trigger when modal/form is open: {}",
            app.toast
        );
    }
}
