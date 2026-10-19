//! TablePlus-style menu bar: File, Edit, View, Connection, Navigate.
//!
//! Shortcuts use egui's command modifier (Cmd on macOS, Ctrl on Linux and Windows).
//! Chords that are Control+Command on macOS use Ctrl+Alt+Shift elsewhere so they
//! do not collapse into a plain Ctrl shortcut.

use eframe::egui::{self, Color32, Frame, Key, KeyboardShortcut, Margin, Modifiers};
use tablex_core::SourceKind;
use uuid::Uuid;

use super::{Screen, TabKind, TableMode, TableXApp};

#[derive(Clone)]
enum MenuAction {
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
    ImportJson,
    ImportSql,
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
}

impl TableXApp {
    pub(super) fn show_menu_bar(&mut self, ui: &mut egui::Ui) {
        let pal = crate::theme::palette(ui.visuals().dark_mode);
        let recent: Vec<(Uuid, String)> = self
            .recent
            .iter()
            .filter_map(|id| self.store.get(*id).map(|config| (*id, config.name.clone())))
            .collect();
        let tab_count = self.tabs.len();
        let show_sidebar = self.show_sidebar;
        let show_inspector = self.show_inspector;
        let show_log = self.show_log;
        let show_results = self.show_results;
        let mut action = None;

        egui::Panel::top("menu-bar")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(pal.chrome)
                    .inner_margin(Margin::symmetric(6, 2)),
            )
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.spacing_mut().button_padding = egui::vec2(10.0, 2.0);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().widgets.hovered.weak_bg_fill = pal.hover;
                ui.visuals_mut().widgets.active.weak_bg_fill = pal.hover;
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button("File", |ui| {
                        ui.set_min_width(280.0);
                        pick(
                            &mut action,
                            ui,
                            "Open…",
                            Some(cmd(Key::O)),
                            MenuAction::Open,
                        );
                        ui.menu_button("Open Recent", |ui| {
                            ui.set_min_width(220.0);
                            if recent.is_empty() {
                                ui.add_enabled(false, egui::Button::new("No recent connections"));
                            }
                            for (id, name) in &recent {
                                if ui.button(name).clicked() {
                                    action = Some(MenuAction::OpenRecent(*id));
                                    ui.close();
                                }
                            }
                        });
                        pick(
                            &mut action,
                            ui,
                            "Save As…",
                            Some(cmd_shift(Key::S)),
                            MenuAction::SaveAs,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "New Workspace",
                            Some(cmd(Key::N)),
                            MenuAction::NewWorkspace,
                        );
                        pick(
                            &mut action,
                            ui,
                            "New SQL Viewer",
                            Some(cmd_shift(Key::O)),
                            MenuAction::NewSql,
                        );
                        ui.separator();
                        pick(&mut action, ui, "Backup…", None, MenuAction::Backup);
                        pick(&mut action, ui, "Restore…", None, MenuAction::Restore);
                        ui.separator();
                        ui.menu_button("Export", |ui| {
                            ui.set_min_width(320.0);
                            pick(
                                &mut action,
                                ui,
                                "Export Tables…",
                                Some(cmd_shift(Key::E)),
                                MenuAction::ExportTables,
                            );
                            pick(
                                &mut action,
                                ui,
                                "Export this Table with Column Selection…",
                                None,
                                MenuAction::ExportColumns,
                            );
                        });
                        ui.menu_button("Import", |ui| {
                            ui.set_min_width(220.0);
                            pick(&mut action, ui, "From CSV…", None, MenuAction::ImportCsv);
                            pick(&mut action, ui, "From JSON…", None, MenuAction::ImportJson);
                            pick(
                                &mut action,
                                ui,
                                "From SQL Dump…",
                                None,
                                MenuAction::ImportSql,
                            );
                        });
                        ui.separator();
                        pick(&mut action, ui, "Close", None, MenuAction::Close);
                    });

                    ui.menu_button("Edit", |ui| {
                        ui.set_min_width(280.0);
                        pick(&mut action, ui, "Undo", Some(cmd(Key::Z)), MenuAction::Undo);
                        pick(
                            &mut action,
                            ui,
                            "Redo",
                            Some(cmd_shift(Key::Z)),
                            MenuAction::Redo,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Commit",
                            Some(cmd(Key::S)),
                            MenuAction::Commit,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Discard",
                            Some(cmd_shift(Key::Delete)),
                            MenuAction::Discard,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Preview",
                            Some(cmd_shift(Key::P)),
                            MenuAction::Preview,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Add Row",
                            Some(cmd(Key::I)),
                            MenuAction::AddRow,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Duplicate Rows",
                            Some(cmd(Key::D)),
                            MenuAction::Duplicate,
                        );
                        ui.separator();
                        pick(&mut action, ui, "Cut", Some(cmd(Key::X)), MenuAction::Cut);
                        pick(&mut action, ui, "Copy", Some(cmd(Key::C)), MenuAction::Copy);
                        pick(
                            &mut action,
                            ui,
                            "Copy Selected Cells",
                            Some(cmd_shift(Key::C)),
                            MenuAction::CopyCells,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Paste",
                            Some(cmd(Key::V)),
                            MenuAction::Paste,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Paste to Selected Cells",
                            Some(cmd_shift(Key::V)),
                            MenuAction::PasteCells,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Delete",
                            Some(cmd(Key::Delete)),
                            MenuAction::Delete,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Select All",
                            Some(cmd(Key::A)),
                            MenuAction::SelectAll,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Toggle Line Comment",
                            Some(cmd(Key::Slash)),
                            MenuAction::LineComment,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Toggle Block Comment",
                            Some(cmd_alt(Key::Slash)),
                            MenuAction::BlockComment,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Increase Font Size",
                            Some(cmd(Key::Equals)),
                            MenuAction::FontUp,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Decrease Font Size",
                            Some(cmd(Key::Minus)),
                            MenuAction::FontDown,
                        );
                        ui.menu_button("Find", |ui| {
                            ui.set_min_width(280.0);
                            pick(
                                &mut action,
                                ui,
                                "Find…",
                                Some(cmd(Key::F)),
                                MenuAction::Find,
                            );
                            pick(
                                &mut action,
                                ui,
                                "Find and Replace…",
                                Some(cmd_alt(Key::F)),
                                MenuAction::FindReplace,
                            );
                            pick(
                                &mut action,
                                ui,
                                "Find Next",
                                Some(cmd(Key::G)),
                                MenuAction::FindNext,
                            );
                            pick(
                                &mut action,
                                ui,
                                "Find Previous",
                                Some(cmd_shift(Key::G)),
                                MenuAction::FindPrev,
                            );
                            pick(
                                &mut action,
                                ui,
                                "Find Items in left sidebar…",
                                Some(cmd_shift(Key::F)),
                                MenuAction::FindItems,
                            );
                        });
                    });

                    ui.menu_button("View", |ui| {
                        ui.set_min_width(300.0);
                        pick(
                            &mut action,
                            ui,
                            check_label(show_sidebar, "Toggle Left Sidebar"),
                            Some(cmd(Key::Num0)),
                            MenuAction::ToggleLeft,
                        );
                        pick(
                            &mut action,
                            ui,
                            check_label(show_inspector, "Toggle Right Sidebar"),
                            Some(bare(Key::Space)),
                            MenuAction::ToggleRight,
                        );
                        pick(
                            &mut action,
                            ui,
                            check_label(show_log, "Toggle Bottom Sidebar"),
                            Some(ctrl_cmd(Key::C)),
                            MenuAction::ToggleBottom,
                        );
                        pick(
                            &mut action,
                            ui,
                            check_label(show_results, "Toggle Query Results Pane"),
                            Some(bare_ctrl(Key::Backtick)),
                            MenuAction::ToggleResults,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Enter Full Screen",
                            Some(fullscreen_shortcut()),
                            MenuAction::FullScreen,
                        );
                    });

                    ui.menu_button("Connection", |ui| {
                        ui.set_min_width(280.0);
                        pick(&mut action, ui, "New…", None, MenuAction::NewConnection);
                        pick(&mut action, ui, "Edit…", None, MenuAction::EditConnection);
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Open a Database…",
                            Some(cmd(Key::K)),
                            MenuAction::OpenDatabase,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Open a Connection…",
                            Some(cmd_shift(Key::K)),
                            MenuAction::OpenConnection,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Run Current Query",
                            Some(cmd(Key::Enter)),
                            MenuAction::RunCurrent,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Run All Queries",
                            Some(cmd_shift(Key::Enter)),
                            MenuAction::RunAll,
                        );
                        pick(
                            &mut action,
                            ui,
                            "View Using Encoding",
                            None,
                            MenuAction::Encoding,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Reload Workspace",
                            Some(cmd(Key::R)),
                            MenuAction::ReloadWorkspace,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Reload Current Tab",
                            Some(cmd_alt(Key::R)),
                            MenuAction::ReloadTab,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Reconnect",
                            Some(cmd_shift(Key::R)),
                            MenuAction::Reconnect,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Disconnect",
                            Some(cmd_alt(Key::Period)),
                            MenuAction::Disconnect,
                        );
                    });

                    ui.menu_button("Navigate", |ui| {
                        ui.set_min_width(280.0);
                        pick(
                            &mut action,
                            ui,
                            "Open Anything",
                            Some(cmd(Key::P)),
                            MenuAction::OpenAnything,
                        );
                        pick(
                            &mut action,
                            ui,
                            "New Tab",
                            Some(cmd(Key::T)),
                            MenuAction::NewTab,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Close Tab",
                            Some(cmd(Key::W)),
                            MenuAction::CloseTab,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Show Table Data",
                            Some(ctrl_cmd(Key::OpenBracket)),
                            MenuAction::ShowData,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Show Table Structure",
                            Some(ctrl_cmd(Key::CloseBracket)),
                            MenuAction::ShowStructure,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Select Next Pane",
                            Some(cmd_alt(Key::CloseBracket)),
                            MenuAction::NextPane,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Select Previous Pane",
                            Some(cmd_alt(Key::OpenBracket)),
                            MenuAction::PrevPane,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Go Back",
                            Some(ctrl_cmd(Key::ArrowLeft)),
                            MenuAction::Back,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Go Forward",
                            Some(ctrl_cmd(Key::ArrowRight)),
                            MenuAction::Forward,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Select Next Tab",
                            Some(cmd(Key::CloseBracket)),
                            MenuAction::NextTab,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Select Previous Tab",
                            Some(cmd(Key::OpenBracket)),
                            MenuAction::PrevTab,
                        );
                        ui.menu_button("Select Tab at Index", |ui| {
                            ui.set_min_width(160.0);
                            for index in 0..9 {
                                let key = match index {
                                    0 => Key::Num1,
                                    1 => Key::Num2,
                                    2 => Key::Num3,
                                    3 => Key::Num4,
                                    4 => Key::Num5,
                                    5 => Key::Num6,
                                    6 => Key::Num7,
                                    7 => Key::Num8,
                                    _ => Key::Num9,
                                };
                                let label = format!("Tab {}", index + 1);
                                if index < tab_count {
                                    pick(
                                        &mut action,
                                        ui,
                                        label,
                                        Some(cmd(key)),
                                        MenuAction::SelectTab(index),
                                    );
                                } else {
                                    ui.add_enabled(false, egui::Button::new(label));
                                }
                            }
                        });
                        pick(
                            &mut action,
                            ui,
                            "Select Next Workspace",
                            Some(cmd_shift(Key::CloseBracket)),
                            MenuAction::NextWorkspace,
                        );
                        pick(
                            &mut action,
                            ui,
                            "Select Previous Workspace",
                            Some(cmd_shift(Key::OpenBracket)),
                            MenuAction::PrevWorkspace,
                        );
                        ui.separator();
                        pick(
                            &mut action,
                            ui,
                            "Split Pane Right",
                            Some(cmd_shift(Key::D)),
                            MenuAction::SplitRight,
                        );
                    });
                });
            });

        if let Some(action) = action {
            self.apply_menu(action);
        }
    }

    pub(super) fn handle_menu_shortcuts(&mut self) {
        let editing = self.ctx.egui_wants_keyboard_input();
        let workspace = self.screen == Screen::Workspace;
        let table = self.active_table_index();
        let query = self.active_query_index();

        // More specific chords first. consume_shortcut ignores extra Shift and Alt.
        if self.take(cmd_shift(Key::O)) {
            self.apply_menu(MenuAction::NewSql);
        } else if self.take(cmd(Key::O)) {
            self.apply_menu(MenuAction::Open);
        }
        if self.take(cmd_shift(Key::S)) {
            self.apply_menu(MenuAction::SaveAs);
        } else if self.take(cmd(Key::S)) {
            self.apply_menu(MenuAction::Commit);
        }
        // Shift/Alt chords are consumed even while typing so they do not fall through
        // to the plain command (extra Shift and Alt are ignored by matches_logically).
        if self.take(cmd_shift(Key::Z)) {
            if !editing {
                self.apply_menu(MenuAction::Redo);
            }
        } else if !editing && self.take(cmd(Key::Z)) {
            self.apply_menu(MenuAction::Undo);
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
        }
        if self.take(cmd_shift(Key::K)) {
            self.apply_menu(MenuAction::OpenConnection);
        } else if self.take(cmd(Key::K)) {
            self.apply_menu(MenuAction::OpenDatabase);
        }
        if self.take(cmd_shift(Key::Enter)) {
            self.apply_menu(MenuAction::RunAll);
        } else if self.take(cmd(Key::Enter)) && workspace {
            if query.is_some() {
                self.apply_menu(MenuAction::RunCurrent);
            } else if let Some(index) = table {
                self.reload_table(index);
            }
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
        } else if !editing && self.take(cmd(Key::F)) {
            if workspace && table.is_some() {
                self.toggle_filters();
            } else {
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
        if self.take(ctrl_cmd(Key::C)) {
            self.apply_menu(MenuAction::ToggleBottom);
        } else if !editing && self.take(cmd_shift(Key::C)) {
            self.apply_menu(MenuAction::CopyCells);
        } else if !editing && self.take(cmd(Key::C)) {
            self.apply_menu(MenuAction::Copy);
        }
        if !editing && self.take(cmd_shift(Key::V)) {
            self.apply_menu(MenuAction::PasteCells);
        } else if !editing && self.take(cmd(Key::V)) {
            self.apply_menu(MenuAction::Paste);
        }
        if !editing && self.take(cmd(Key::X)) {
            self.apply_menu(MenuAction::Cut);
        }
        if !editing && self.take(cmd(Key::A)) {
            self.apply_menu(MenuAction::SelectAll);
        }
        if !editing && self.take(cmd_shift(Key::Delete)) {
            self.apply_menu(MenuAction::Discard);
        } else if !editing && self.take(cmd(Key::Delete)) {
            self.apply_menu(MenuAction::Delete);
        }
        if self.take(cmd_alt(Key::Slash)) {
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
            self.apply_menu(MenuAction::AddRow);
        }
        if self.take(cmd_shift(Key::D)) {
            self.apply_menu(MenuAction::SplitRight);
        } else if !editing && self.take(cmd(Key::D)) {
            self.apply_menu(MenuAction::Duplicate);
        }
        if self.take(cmd(Key::N)) {
            self.apply_menu(MenuAction::NewWorkspace);
        }
        if self.take(cmd(Key::T)) {
            self.apply_menu(MenuAction::NewTab);
        }
        if self.take(cmd(Key::W)) {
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
        if !editing && self.take(bare(Key::Space)) && workspace {
            self.apply_menu(MenuAction::ToggleRight);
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
            if let Some(index) = table {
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
    }

    fn take(&mut self, shortcut: KeyboardShortcut) -> bool {
        self.ctx
            .input_mut(|input| input.consume_shortcut(&shortcut))
    }

    fn apply_menu(&mut self, action: MenuAction) {
        match action {
            MenuAction::Open | MenuAction::OpenConnection => {
                self.screen = Screen::Welcome;
                self.push_toast("Choose a connection.");
            }
            MenuAction::OpenRecent(id) => self.connect_id(id),
            MenuAction::SaveAs => self.stub("Save As"),
            MenuAction::NewWorkspace | MenuAction::NextWorkspace | MenuAction::PrevWorkspace => {
                self.stub("Workspaces")
            }
            MenuAction::NewSql | MenuAction::NewTab => self.new_query(),
            MenuAction::Backup => {
                self.backup_selected();
                let message = self.status.clone();
                self.push_toast(message);
            }
            MenuAction::Restore => {
                self.restore_selected();
                let message = self.status.clone();
                self.push_toast(message);
            }
            MenuAction::ExportTables => self.stub("Export Tables"),
            MenuAction::ExportColumns => self.stub("Export this Table with Column Selection"),
            MenuAction::ImportCsv => self.open_import_kind(SourceKind::Csv),
            MenuAction::ImportJson => self.open_import_kind(SourceKind::Json),
            MenuAction::ImportSql => self.stub("Import from SQL Dump"),
            MenuAction::Close => self.close_file(),
            MenuAction::Undo => self.stub("Undo"),
            MenuAction::Redo => self.stub("Redo"),
            MenuAction::Commit => self.stub("Commit"),
            MenuAction::Discard => self.stub("Discard"),
            MenuAction::Preview => self.push_toast("Quick Look is not in this version yet."),
            MenuAction::AddRow => self.push_toast(
                "Adding rows is not in this version yet. TODO: inline insert and commit.",
            ),
            MenuAction::Duplicate => self.stub("Duplicate Rows"),
            MenuAction::Cut => self.stub("Cut"),
            MenuAction::Copy | MenuAction::CopyCells => self.copy_selected_row(),
            MenuAction::Paste | MenuAction::PasteCells => self.stub("Paste"),
            MenuAction::Delete => self.stub("Delete"),
            MenuAction::SelectAll => self.stub("Select All"),
            MenuAction::LineComment => self.toggle_line_comment(),
            MenuAction::BlockComment => self.stub("Toggle Block Comment"),
            MenuAction::FontUp => self.bump_zoom(1.0),
            MenuAction::FontDown => self.bump_zoom(-1.0),
            MenuAction::Find => {
                if self.active_table_index().is_some() {
                    self.toggle_filters();
                } else {
                    self.stub("Find");
                }
            }
            MenuAction::FindReplace => self.stub("Find and Replace"),
            MenuAction::FindNext => self.stub("Find Next"),
            MenuAction::FindPrev => self.stub("Find Previous"),
            MenuAction::FindItems | MenuAction::OpenAnything => self.focus_items(),
            MenuAction::ToggleLeft => self.show_sidebar = !self.show_sidebar,
            MenuAction::ToggleRight => self.show_inspector = !self.show_inspector,
            MenuAction::ToggleBottom => {
                self.show_log = !self.show_log;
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
                } else if self.active_table_index().is_some() {
                    self.push_toast(
                        "Open an SQL Query tab to run a query. Ctrl+Enter reloads the table.",
                    );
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
            MenuAction::Encoding => self.stub("View Using Encoding"),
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
            MenuAction::ShowData => self.set_table_mode(TableMode::Data),
            MenuAction::ShowStructure => self.set_table_mode(TableMode::Structure),
            MenuAction::NextPane | MenuAction::PrevPane => self.stub("Select Pane"),
            MenuAction::Back => self.stub("Go Back"),
            MenuAction::Forward => self.stub("Go Forward"),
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
            MenuAction::SplitRight => self.stub("Split Pane Right"),
        }
    }

    fn stub(&mut self, name: &str) {
        self.push_toast(format!("{name} is not in this version yet."));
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
        self.show_sidebar = true;
        self.sidebar_tab = super::SidebarTab::Items;
        self.focus_item_search = true;
    }

    fn bump_zoom(&mut self, steps: f32) {
        self.ui_zoom = (self.ui_zoom + steps * 0.1).clamp(0.8, 1.6);
        self.ctx.set_zoom_factor(self.ui_zoom);
        self.push_toast(format!("Font size {:.0}%.", self.ui_zoom * 100.0));
    }

    fn copy_selected_row(&mut self) {
        let Some(pairs) = self.active_row() else {
            self.push_toast("Select a row to copy.");
            return;
        };
        let text = pairs
            .iter()
            .map(|(_, value)| value.display())
            .collect::<Vec<_>>()
            .join("\t");
        self.ctx.copy_text(text);
        self.push_toast("Copied the selected row.");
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
        self.tabs[index].mode = mode;
        self.reload_table(index);
        self.screen = Screen::Workspace;
    }

    fn reload_current_tab(&mut self) {
        let Some(index) = self.active_index() else {
            self.push_toast("Nothing to reload.");
            return;
        };
        match self.tabs[index].kind {
            TabKind::Table => self.reload_table(index),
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

    fn active_table_index(&self) -> Option<usize> {
        let index = self.active_index()?;
        (self.tabs[index].kind == TabKind::Table).then_some(index)
    }

    fn active_query_index(&self) -> Option<usize> {
        let index = self.active_index()?;
        (self.tabs[index].kind == TabKind::Query).then_some(index)
    }
}

fn pick(
    action: &mut Option<MenuAction>,
    ui: &mut egui::Ui,
    label: impl Into<egui::WidgetText>,
    shortcut: Option<KeyboardShortcut>,
    next: MenuAction,
) {
    let mut button = egui::Button::new(label);
    if let Some(shortcut) = shortcut {
        button = button.shortcut_text(ui.ctx().format_shortcut(&shortcut));
    }
    if ui.add(button).clicked() {
        *action = Some(next);
        ui.close();
    }
}

fn check_label(on: bool, label: &str) -> String {
    if on {
        format!("✓  {label}")
    } else {
        label.to_string()
    }
}

fn cmd(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND, key)
}

fn cmd_shift(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, key)
}

fn cmd_alt(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::ALT, key)
}

fn bare(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::NONE, key)
}

fn bare_ctrl(key: Key) -> KeyboardShortcut {
    KeyboardShortcut::new(Modifiers::CTRL, key)
}

/// Control+Command on macOS. Ctrl+Alt+Shift elsewhere, so it does not match a plain Ctrl chord.
fn ctrl_cmd(key: Key) -> KeyboardShortcut {
    let mods = if cfg!(target_os = "macos") {
        Modifiers::CTRL | Modifiers::COMMAND
    } else {
        Modifiers::ALT | Modifiers::SHIFT | Modifiers::COMMAND
    };
    KeyboardShortcut::new(mods, key)
}

fn fullscreen_shortcut() -> KeyboardShortcut {
    if cfg!(target_os = "macos") {
        KeyboardShortcut::new(Modifiers::CTRL | Modifiers::COMMAND, Key::F)
    } else {
        KeyboardShortcut::new(Modifiers::NONE, Key::F11)
    }
}
