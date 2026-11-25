//! macOS application menu. Other platforms keep the in-window bar.

use super::menu::MenuAction;
use super::menu_model::MenuBar;
#[cfg(target_os = "macos")]
use super::menu_model::{MenuNode, SystemItem};

pub(super) fn sync(model: &[MenuBar]) {
    #[cfg(target_os = "macos")]
    macos::sync(model);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = model;
    }
}

pub(super) fn poll() -> Option<MenuAction> {
    #[cfg(target_os = "macos")]
    {
        macos::poll()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::cell::RefCell;

    use eframe::egui::{Key, KeyboardShortcut};
    use muda::accelerator::{Accelerator, Code, Modifiers};
    use muda::{
        AboutMetadata, CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
    };

    use super::{MenuAction, MenuBar, MenuNode, SystemItem};

    thread_local! {
        static INSTALLED: RefCell<Option<(String, Menu)>> = const { RefCell::new(None) };
    }

    pub(super) fn sync(model: &[MenuBar]) {
        let signature = signature(model);
        INSTALLED.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.as_ref().is_some_and(|(seen, _)| seen == &signature) {
                return;
            }
            if let Some((_, old)) = slot.take() {
                old.remove_for_nsapp();
            }
            let menu = build(model);
            menu.init_for_nsapp();
            *slot = Some((signature, menu));
        });
    }

    pub(super) fn poll() -> Option<MenuAction> {
        let event = MenuEvent::receiver().try_recv().ok()?;
        MenuAction::from_id(event.id.as_ref())
    }

    fn build(model: &[MenuBar]) -> Menu {
        let menu = Menu::new();
        for bar in model {
            // App menu title must be "TableX" (not the binary name "tablex").
            // The bold menu-bar label still comes from CFBundleName (.app) or the
            // executable name (bare `tablex`). apps/tablex re-titles this item after
            // init; prefer `scripts/run-mac.sh` for a correct menu bar under cargo.
            let title = if bar.system && bar.title == "TableX" {
                "TableX"
            } else {
                bar.title.as_str()
            };
            let submenu = Submenu::new(title, true);
            append_nodes(&submenu, &bar.items);
            if bar.title == "Window" {
                submenu.set_as_windows_menu_for_nsapp();
            }
            let _ = menu.append(&submenu);
        }
        menu
    }

    fn append_nodes(parent: &Submenu, nodes: &[MenuNode]) {
        for node in nodes {
            match node {
                MenuNode::Separator => {
                    let item = PredefinedMenuItem::separator();
                    let _ = parent.append(&item);
                }
                MenuNode::System(kind) => {
                    let item = system_item(*kind);
                    let _ = parent.append(&item);
                }
                MenuNode::Submenu { label, items } => {
                    let submenu = Submenu::new(label, true);
                    append_nodes(&submenu, items);
                    let _ = parent.append(&submenu);
                }
                MenuNode::Item {
                    label,
                    shortcut,
                    action,
                    enabled,
                    checked,
                } => {
                    if *action == MenuAction::FullScreen {
                        let item = PredefinedMenuItem::fullscreen(None);
                        let _ = parent.append(&item);
                    } else {
                        let accelerator = shortcut.as_ref().and_then(accelerator_for);
                        if *checked {
                            let item =
                                CheckMenuItem::with_id(action.id(), label, *enabled, true, accelerator);
                            let _ = parent.append(&item);
                        } else {
                            let item = MenuItem::with_id(action.id(), label, *enabled, accelerator);
                            let _ = parent.append(&item);
                        }
                    }
                }
            }
        }
    }

    fn system_item(kind: SystemItem) -> PredefinedMenuItem {
        match kind {
            SystemItem::About => PredefinedMenuItem::about(
                Some("About TableX"),
                Some(AboutMetadata {
                    name: Some("TableX".into()),
                    version: Some(env!("CARGO_PKG_VERSION").into()),
                    ..AboutMetadata::default()
                }),
            ),
            SystemItem::Services => PredefinedMenuItem::services(None),
            SystemItem::Hide => PredefinedMenuItem::hide(Some("Hide TableX")),
            SystemItem::HideOthers => PredefinedMenuItem::hide_others(None),
            SystemItem::ShowAll => PredefinedMenuItem::show_all(None),
            SystemItem::Quit => PredefinedMenuItem::quit(Some("Quit TableX")),
            SystemItem::Minimize => PredefinedMenuItem::minimize(None),
            SystemItem::Zoom => PredefinedMenuItem::zoom(None),
            SystemItem::BringAllToFront => PredefinedMenuItem::bring_all_to_front(None),
        }
    }

    fn accelerator_for(shortcut: &KeyboardShortcut) -> Option<Accelerator> {
        let code = code_for(shortcut.logical_key)?;
        let mut mods = Modifiers::empty();
        if shortcut.modifiers.command {
            mods |= Modifiers::META;
        }
        if shortcut.modifiers.ctrl {
            mods |= Modifiers::CONTROL;
        }
        if shortcut.modifiers.shift {
            mods |= Modifiers::SHIFT;
        }
        if shortcut.modifiers.alt {
            mods |= Modifiers::ALT;
        }
        Some(Accelerator::new(mods, code))
    }

    fn code_for(key: Key) -> Option<Code> {
        Some(match key {
            Key::A => Code::KeyA,
            Key::B => Code::KeyB,
            Key::C => Code::KeyC,
            Key::D => Code::KeyD,
            Key::E => Code::KeyE,
            Key::F => Code::KeyF,
            Key::G => Code::KeyG,
            Key::I => Code::KeyI,
            Key::K => Code::KeyK,
            Key::N => Code::KeyN,
            Key::O => Code::KeyO,
            Key::P => Code::KeyP,
            Key::R => Code::KeyR,
            Key::S => Code::KeyS,
            Key::T => Code::KeyT,
            Key::V => Code::KeyV,
            Key::W => Code::KeyW,
            Key::X => Code::KeyX,
            Key::Z => Code::KeyZ,
            Key::Num0 => Code::Digit0,
            Key::Num1 => Code::Digit1,
            Key::Num2 => Code::Digit2,
            Key::Num3 => Code::Digit3,
            Key::Num4 => Code::Digit4,
            Key::Num5 => Code::Digit5,
            Key::Num6 => Code::Digit6,
            Key::Num7 => Code::Digit7,
            Key::Num8 => Code::Digit8,
            Key::Num9 => Code::Digit9,
            Key::Space => Code::Space,
            Key::Enter => Code::Enter,
            // AppKit's ⌫ key is U+007F (`Code::Delete`). `Code::Backspace` is U+0008
            // and does not match the Mac delete key, so both egui names map here.
            // Edit → Delete uses Backspace; Discard keeps Shift+Delete. The action
            // stages a row delete or deletes to the line start — it does not DROP.
            Key::Backspace | Key::Delete => Code::Delete,
            Key::ArrowLeft => Code::ArrowLeft,
            Key::ArrowRight => Code::ArrowRight,
            Key::Minus => Code::Minus,
            Key::Equals => Code::Equal,
            Key::Slash => Code::Slash,
            Key::Period => Code::Period,
            Key::Comma => Code::Comma,
            Key::OpenBracket => Code::BracketLeft,
            Key::CloseBracket => Code::BracketRight,
            Key::Backtick => Code::Backquote,
            Key::F11 => Code::F11,
            _ => return None,
        })
    }

    fn signature(model: &[MenuBar]) -> String {
        let mut out = String::new();
        for bar in model {
            out.push_str(&bar.title);
            out.push('|');
            sign_nodes(&mut out, &bar.items);
            out.push(';');
        }
        out
    }

    fn sign_nodes(out: &mut String, nodes: &[MenuNode]) {
        for node in nodes {
            match node {
                MenuNode::Separator => out.push_str("-/"),
                MenuNode::System(kind) => {
                    out.push_str(&format!("sys{:?}/", *kind as u8));
                }
                MenuNode::Submenu { label, items } => {
                    out.push_str(label);
                    out.push('[');
                    sign_nodes(out, items);
                    out.push(']');
                }
                MenuNode::Item {
                    label,
                    action,
                    enabled,
                    checked,
                    ..
                } => {
                    out.push_str(label);
                    out.push(':');
                    out.push_str(&action.id());
                    out.push(if *enabled { '1' } else { '0' });
                    out.push(if *checked { '1' } else { '0' });
                    out.push('/');
                }
            }
        }
    }
}
