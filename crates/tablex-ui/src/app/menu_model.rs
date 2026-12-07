//! One menu tree for the in-window bar and the macOS menu bar.

use eframe::egui::{Key, KeyboardShortcut};
use uuid::Uuid;

use super::menu::{
    bare, bare_ctrl, cmd, cmd_alt, cmd_shift, ctrl_cmd, fullscreen_shortcut, MenuAction,
};

#[derive(Clone)]
pub(super) struct MenuBar {
    pub title: String,
    /// App and Window menus are installed on macOS only.
    pub system: bool,
    pub items: Vec<MenuNode>,
}

#[derive(Clone)]
pub(super) enum MenuNode {
    Item {
        label: String,
        shortcut: Option<KeyboardShortcut>,
        action: MenuAction,
        enabled: bool,
        checked: bool,
    },
    Submenu {
        label: String,
        items: Vec<MenuNode>,
    },
    Separator,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    System(SystemItem),
}

#[derive(Clone, Copy)]
pub(super) enum SystemItem {
    About,
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Quit,
    Minimize,
    Zoom,
    BringAllToFront,
}

pub(super) fn workspace_menu(
    recent: &[(Uuid, String)],
    tab_count: usize,
    show_sidebar: bool,
    show_inspector: bool,
    show_log: bool,
    show_results: bool,
    can_undo: bool,
    can_redo: bool,
) -> Vec<MenuBar> {
    let mut recent_items = Vec::new();
    if recent.is_empty() {
        recent_items.push(disabled("No recent connections"));
    } else {
        for (id, name) in recent {
            recent_items.push(item(name, None, MenuAction::OpenRecent(*id)));
        }
    }

    let mut tab_items = Vec::new();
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
            tab_items.push(item(&label, Some(cmd(key)), MenuAction::SelectTab(index)));
        } else {
            tab_items.push(MenuNode::Item {
                label,
                shortcut: Some(cmd(key)),
                action: MenuAction::SelectTab(index),
                enabled: false,
                checked: false,
            });
        }
    }

    vec![
        MenuBar {
            title: "TableX".into(),
            system: true,
            items: vec![
                MenuNode::System(SystemItem::About),
                MenuNode::Separator,
                item("Settings…", Some(cmd(Key::Comma)), MenuAction::Settings),
                item(
                    "Keyboard Shortcuts…",
                    Some(cmd_shift(Key::Slash)),
                    MenuAction::Shortcuts,
                ),
                MenuNode::Separator,
                MenuNode::System(SystemItem::Services),
                MenuNode::Separator,
                MenuNode::System(SystemItem::Hide),
                MenuNode::System(SystemItem::HideOthers),
                MenuNode::System(SystemItem::ShowAll),
                MenuNode::Separator,
                MenuNode::System(SystemItem::Quit),
            ],
        },
        MenuBar {
            title: "File".into(),
            system: false,
            items: vec![
                item("Open…", Some(cmd(Key::O)), MenuAction::Open),
                MenuNode::Submenu {
                    label: "Open Recent".into(),
                    items: recent_items,
                },
                item("Save As…", Some(cmd_shift(Key::S)), MenuAction::SaveAs),
                MenuNode::Separator,
                item("New Workspace", Some(cmd(Key::N)), MenuAction::NewWorkspace),
                item(
                    "New SQL Viewer",
                    Some(cmd_shift(Key::O)),
                    MenuAction::NewSql,
                ),
                item("New SQL Query", Some(cmd(Key::E)), MenuAction::NewSql),
                MenuNode::Separator,
                item("Backup…", None, MenuAction::Backup),
                item("Restore…", None, MenuAction::Restore),
                MenuNode::Separator,
                MenuNode::Submenu {
                    label: "Export".into(),
                    items: vec![
                        item(
                            "Export Tables…",
                            Some(cmd_shift(Key::E)),
                            MenuAction::ExportTables,
                        ),
                        item(
                            "Export this Table with Column Selection…",
                            None,
                            MenuAction::ExportColumns,
                        ),
                    ],
                },
                MenuNode::Submenu {
                    label: "Import".into(),
                    items: vec![
                        item("From CSV…", None, MenuAction::ImportCsv),
                        item("From TSV…", None, MenuAction::ImportTsv),
                        item("From JSON…", None, MenuAction::ImportJson),
                        item("From Excel…", None, MenuAction::ImportExcel),
                        item("From SQL Dump…", None, MenuAction::ImportSql),
                    ],
                },
                MenuNode::Separator,
                item("Open Import Job…", None, MenuAction::OpenImportJob),
                item("Save Import Job…", None, MenuAction::SaveImportJob),
                MenuNode::Separator,
                item("Close", None, MenuAction::Close),
            ],
        },
        MenuBar {
            title: "Edit".into(),
            system: false,
            items: vec![
                enabled_item("Undo", Some(cmd(Key::Z)), MenuAction::Undo, can_undo),
                enabled_item(
                    "Redo",
                    Some(if cfg!(target_os = "macos") {
                        cmd_shift(Key::Z)
                    } else {
                        // Windows / Linux: Ctrl+Y; Shift+Ctrl+Z still works via shortcuts.
                        cmd(Key::Y)
                    }),
                    MenuAction::Redo,
                    can_redo,
                ),
                MenuNode::Separator,
                item("Commit", Some(cmd(Key::S)), MenuAction::Commit),
                item("Discard", Some(cmd_shift(Key::Delete)), MenuAction::Discard),
                item("Preview", Some(cmd_shift(Key::P)), MenuAction::Preview),
                MenuNode::Separator,
                item("Add Row", Some(cmd(Key::I)), MenuAction::AddRow),
                item("Duplicate Rows", Some(cmd(Key::D)), MenuAction::Duplicate),
                MenuNode::Separator,
                item("Cut", Some(cmd(Key::X)), MenuAction::Cut),
                item("Copy", Some(cmd(Key::C)), MenuAction::Copy),
                item("Copy as CSV", None, MenuAction::CopyCsv),
                item("Copy as SQL INSERT", None, MenuAction::CopySql),
                item(
                    "Copy Selected Cells",
                    Some(cmd_shift(Key::C)),
                    MenuAction::CopyCells,
                ),
                item("Paste", Some(cmd(Key::V)), MenuAction::Paste),
                item(
                    "Paste to Selected Cells",
                    Some(cmd_shift(Key::V)),
                    MenuAction::PasteCells,
                ),
                MenuNode::Separator,
                item("Delete", Some(cmd(Key::Backspace)), MenuAction::Delete),
                item("Select All", Some(cmd(Key::A)), MenuAction::SelectAll),
                MenuNode::Separator,
                item(
                    "Toggle Line Comment",
                    Some(cmd(Key::Slash)),
                    MenuAction::LineComment,
                ),
                item(
                    "Toggle Block Comment",
                    Some(cmd_alt(Key::Slash)),
                    MenuAction::BlockComment,
                ),
                item(
                    "Increase Font Size",
                    Some(cmd(Key::Equals)),
                    MenuAction::FontUp,
                ),
                item(
                    "Decrease Font Size",
                    Some(cmd(Key::Minus)),
                    MenuAction::FontDown,
                ),
                MenuNode::Submenu {
                    label: "Find".into(),
                    items: vec![
                        item("Find…", Some(cmd(Key::F)), MenuAction::Find),
                        item(
                            "Find and Replace…",
                            Some(cmd_alt(Key::F)),
                            MenuAction::FindReplace,
                        ),
                        item("Find Next", Some(cmd(Key::G)), MenuAction::FindNext),
                        item(
                            "Find Previous",
                            Some(cmd_shift(Key::G)),
                            MenuAction::FindPrev,
                        ),
                        item(
                            "Find Items in left sidebar…",
                            Some(cmd_shift(Key::F)),
                            MenuAction::FindItems,
                        ),
                    ],
                },
            ],
        },
        MenuBar {
            title: "View".into(),
            system: false,
            items: vec![
                check(
                    show_sidebar,
                    "Toggle Left Sidebar",
                    Some(cmd(Key::Num0)),
                    MenuAction::ToggleLeft,
                ),
                check(
                    show_inspector,
                    "Toggle Right Sidebar",
                    Some(bare(Key::Space)),
                    MenuAction::ToggleRight,
                ),
                check(
                    show_log,
                    "Toggle Bottom Sidebar",
                    Some(ctrl_cmd(Key::C)),
                    MenuAction::ToggleBottom,
                ),
                check(
                    show_results,
                    "Toggle Query Results Pane",
                    Some(bare_ctrl(Key::Backtick)),
                    MenuAction::ToggleResults,
                ),
                MenuNode::Separator,
                item("Settings…", Some(cmd(Key::Comma)), MenuAction::Settings),
                item(
                    "Keyboard Shortcuts…",
                    Some(cmd_shift(Key::Slash)),
                    MenuAction::Shortcuts,
                ),
                item(
                    "Enter Full Screen",
                    Some(fullscreen_shortcut()),
                    MenuAction::FullScreen,
                ),
            ],
        },
        MenuBar {
            title: "Connection".into(),
            system: false,
            items: vec![
                item("New…", None, MenuAction::NewConnection),
                item("Edit…", None, MenuAction::EditConnection),
                MenuNode::Separator,
                item(
                    "Open a Database…",
                    Some(cmd(Key::K)),
                    MenuAction::OpenDatabase,
                ),
                item(
                    "Open a Connection…",
                    Some(cmd_shift(Key::K)),
                    MenuAction::OpenConnection,
                ),
                MenuNode::Separator,
                item(
                    "Run Current Query",
                    Some(cmd(Key::Enter)),
                    MenuAction::RunCurrent,
                ),
                item(
                    "Run All Queries",
                    Some(cmd_shift(Key::Enter)),
                    MenuAction::RunAll,
                ),
                item("View Using Encoding", None, MenuAction::Encoding),
                MenuNode::Separator,
                item(
                    "Reload Workspace",
                    Some(cmd(Key::R)),
                    MenuAction::ReloadWorkspace,
                ),
                item(
                    "Reload Current Tab",
                    Some(cmd_alt(Key::R)),
                    MenuAction::ReloadTab,
                ),
                item("Reconnect", Some(cmd_shift(Key::R)), MenuAction::Reconnect),
                item(
                    "Disconnect",
                    Some(cmd_alt(Key::Period)),
                    MenuAction::Disconnect,
                ),
            ],
        },
        MenuBar {
            title: "Navigate".into(),
            system: false,
            items: vec![
                item("Open Anything", Some(cmd(Key::P)), MenuAction::OpenAnything),
                item("New Tab", Some(cmd(Key::T)), MenuAction::NewTab),
                item("Close Tab", Some(cmd(Key::W)), MenuAction::CloseTab),
                item("Close All Tabs", None, MenuAction::CloseAllTabs),
                MenuNode::Separator,
                item(
                    "Show Table Data",
                    Some(ctrl_cmd(Key::OpenBracket)),
                    MenuAction::ShowData,
                ),
                item(
                    "Show Table Structure",
                    Some(ctrl_cmd(Key::CloseBracket)),
                    MenuAction::ShowStructure,
                ),
                item(
                    "Select Next Pane",
                    Some(cmd_alt(Key::CloseBracket)),
                    MenuAction::NextPane,
                ),
                item(
                    "Select Previous Pane",
                    Some(cmd_alt(Key::OpenBracket)),
                    MenuAction::PrevPane,
                ),
                item("Go Back", Some(ctrl_cmd(Key::ArrowLeft)), MenuAction::Back),
                item(
                    "Go Forward",
                    Some(ctrl_cmd(Key::ArrowRight)),
                    MenuAction::Forward,
                ),
                MenuNode::Separator,
                item(
                    "Select Next Tab",
                    Some(cmd(Key::CloseBracket)),
                    MenuAction::NextTab,
                ),
                item(
                    "Select Previous Tab",
                    Some(cmd(Key::OpenBracket)),
                    MenuAction::PrevTab,
                ),
                MenuNode::Submenu {
                    label: "Select Tab at Index".into(),
                    items: tab_items,
                },
                item(
                    "Select Next Workspace",
                    Some(cmd_shift(Key::CloseBracket)),
                    MenuAction::NextWorkspace,
                ),
                item(
                    "Select Previous Workspace",
                    Some(cmd_shift(Key::OpenBracket)),
                    MenuAction::PrevWorkspace,
                ),
                MenuNode::Separator,
                item(
                    "Split Pane Right",
                    Some(cmd_shift(Key::D)),
                    MenuAction::SplitRight,
                ),
                item(
                    "Split Pane Down",
                    Some(cmd_alt(Key::D)),
                    MenuAction::SplitDown,
                ),
                item(
                    "Close Split Pane",
                    Some(cmd_shift(Key::W)),
                    MenuAction::ClosePane,
                ),
                item(
                    "Unsplit All Panes",
                    None,
                    MenuAction::UnsplitAll,
                ),
            ],
        },
        MenuBar {
            title: "Window".into(),
            system: true,
            items: vec![
                MenuNode::System(SystemItem::Minimize),
                MenuNode::System(SystemItem::Zoom),
                MenuNode::Separator,
                MenuNode::System(SystemItem::BringAllToFront),
            ],
        },
    ]
}

fn item(label: &str, shortcut: Option<KeyboardShortcut>, action: MenuAction) -> MenuNode {
    enabled_item(label, shortcut, action, true)
}

fn enabled_item(
    label: &str,
    shortcut: Option<KeyboardShortcut>,
    action: MenuAction,
    enabled: bool,
) -> MenuNode {
    MenuNode::Item {
        label: label.to_string(),
        shortcut,
        action,
        enabled,
        checked: false,
    }
}

fn check(
    on: bool,
    label: &str,
    shortcut: Option<KeyboardShortcut>,
    action: MenuAction,
) -> MenuNode {
    MenuNode::Item {
        label: label.to_string(),
        shortcut,
        action,
        enabled: true,
        checked: on,
    }
}

fn disabled(label: &str) -> MenuNode {
    MenuNode::Item {
        label: label.to_string(),
        shortcut: None,
        action: MenuAction::Open,
        enabled: false,
        checked: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(show_sidebar: bool) -> Vec<String> {
        workspace_menu(&[], 0, show_sidebar, false, true, true, false, false)
            .into_iter()
            .map(|bar| bar.title)
            .collect()
    }

    #[test]
    fn menu_roots_match_tableplus() {
        assert_eq!(
            titles(true),
            [
                "TableX",
                "File",
                "Edit",
                "View",
                "Connection",
                "Navigate",
                "Window"
            ]
        );
    }

    #[test]
    fn open_is_command_o_and_left_sidebar_follows_state() {
        let open = workspace_menu(&[], 2, true, false, false, true, false, false);
        let file = open.iter().find(|bar| bar.title == "File").unwrap();
        match &file.items[0] {
            MenuNode::Item {
                label,
                shortcut,
                action,
                ..
            } => {
                assert_eq!(label, "Open…");
                assert_eq!(*action, MenuAction::Open);
                let shortcut = shortcut.unwrap();
                assert_eq!(shortcut.logical_key, Key::O);
                assert!(shortcut.modifiers.command);
            }
            _ => panic!("Open should be the first File item"),
        }
        let view = open.iter().find(|bar| bar.title == "View").unwrap();
        match &view.items[0] {
            MenuNode::Item { checked, .. } => assert!(*checked),
            _ => panic!("Toggle Left should be a check item"),
        }
        let hidden = workspace_menu(&[], 0, false, false, true, true, false, false);
        let view = hidden.iter().find(|bar| bar.title == "View").unwrap();
        match &view.items[0] {
            MenuNode::Item { checked, .. } => assert!(!*checked),
            _ => panic!("Toggle Left should be a check item"),
        }
    }

    #[test]
    fn app_menu_starts_with_about() {
        let menu = workspace_menu(&[], 0, true, true, true, true, false, false);
        match &menu[0].items[0] {
            MenuNode::System(SystemItem::About) => {}
            _ => panic!("the app menu should start with About"),
        }
    }

    #[test]
    fn undo_redo_follow_enabled_flags() {
        let menu = workspace_menu(&[], 0, true, true, true, true, true, false);
        let edit = menu.iter().find(|bar| bar.title == "Edit").unwrap();
        match &edit.items[0] {
            MenuNode::Item {
                label,
                enabled,
                action,
                ..
            } => {
                assert_eq!(label, "Undo");
                assert!(*enabled);
                assert_eq!(*action, MenuAction::Undo);
            }
            _ => panic!("Undo should be first Edit item"),
        }
        match &edit.items[1] {
            MenuNode::Item {
                label,
                enabled,
                action,
                ..
            } => {
                assert_eq!(label, "Redo");
                assert!(!*enabled);
                assert_eq!(*action, MenuAction::Redo);
            }
            _ => panic!("Redo should be second Edit item"),
        }
    }
}
