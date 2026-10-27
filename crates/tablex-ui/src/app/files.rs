//! Native save / open dialogs.
//!
//! macOS uses osascript. Linux uses zenity. Windows uses `rfd` (the native
//! common-item dialog). A missing backend or a failed dialog command is
//! [`Picked::Unavailable`] so the caller can show the in-app path field.
//! User cancel stays [`Picked::Cancel`] and does nothing.
//!
//! The import file list uses [`pick_import_files`], which is the same `rfd` call
//! on Linux, macOS, and Windows.

use std::path::{Path, PathBuf};
#[cfg(not(target_os = "windows"))]
use std::process::Command;

use tablex_core::SourceKind;

#[derive(Clone, Copy)]
pub(super) enum PickKind {
    SaveFile,
    Folder,
    OpenFile,
    /// Any file (SSL keys, certs, SQLite databases).
    OpenAny,
}

/// What a native dialog did. Cancel and failure are different: failure opens
/// the in-app path field, cancel leaves the screen alone.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Picked {
    One(PathBuf),
    Many(Vec<PathBuf>),
    Cancel,
    Unavailable,
}

/// Native dialogs are usable on this machine.
///
/// Linux needs zenity. When this is false, callers open the in-app path field
/// instead of treating a missing dialog as a cancel.
pub(super) fn native_picker_ready() -> bool {
    picker_unavailable_message().is_none()
}

/// `rfd` on Linux shells out to zenity and returns `None` both when the person
/// cancels and when zenity is missing. Callers can toast this before opening.
pub(super) fn picker_unavailable_message() -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    {
        let ready = Command::new("zenity")
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if !ready {
            return Some("File dialogs need zenity, which is not installed.");
        }
    }
    None
}

/// Multi-select files for the current source kind.
///
/// `rfd` opens the native dialog on Windows as well as macOS and Linux, so
/// this does not go through zenity or osascript.
pub(super) fn pick_import_files(kind: SourceKind) -> Option<Vec<PathBuf>> {
    let extensions = kind.extensions();
    if extensions.is_empty() {
        return None;
    }
    rfd::FileDialog::new()
        .set_title("Add files")
        .add_filter(kind.label(), extensions)
        .pick_files()
}

pub(super) fn pick_folder(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
}

pub(super) fn pick_import_job(save: bool, suggested: &Path) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(if save {
            "Save import job"
        } else {
            "Open import job"
        })
        .add_filter("TableX import job", &["tablex-import"]);
    if let Some(parent) = suggested.parent() {
        if !parent.as_os_str().is_empty() {
            dialog = dialog.set_directory(parent);
        }
    }
    if save {
        if let Some(name) = suggested.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        dialog.save_file()
    } else {
        dialog.pick_file()
    }
}

pub(super) fn pick_path(kind: PickKind, title: &str, suggested: &str) -> Picked {
    let suggested = absolute_suggestion(suggested);
    #[cfg(target_os = "macos")]
    {
        pick_macos(kind, title, &suggested)
    }
    #[cfg(target_os = "windows")]
    {
        pick_windows(kind, title, &suggested)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        pick_zenity(kind, title, &suggested)
    }
}

/// `rfd` returns `None` both for cancel and when its backend is missing.
/// A second ready-check tells those apart.
pub(super) fn option_path(path: Option<PathBuf>) -> Picked {
    match path {
        Some(path) => Picked::One(path),
        None if native_picker_ready() => Picked::Cancel,
        None => Picked::Unavailable,
    }
}

pub(super) fn option_paths(paths: Option<Vec<PathBuf>>) -> Picked {
    match paths {
        Some(paths) if !paths.is_empty() => Picked::Many(paths),
        Some(_) => Picked::Cancel,
        None if native_picker_ready() => Picked::Cancel,
        None => Picked::Unavailable,
    }
}

pub(super) fn user_home() -> String {
    for key in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(key) {
            if !home.is_empty() {
                return home;
            }
        }
    }
    ".".into()
}

fn absolute_suggestion(suggested: &str) -> String {
    let trimmed = suggested.trim();
    if trimmed.is_empty() {
        return user_home();
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        trimmed.to_string()
    } else {
        Path::new(&user_home())
            .join(trimmed)
            .display()
            .to_string()
    }
}

/// Directory and file name passed into a native save / open dialog.
///
/// Only the Windows `rfd` dialog consumes this. Linux and macOS pass the
/// suggestion string straight through, and the unit tests still check the split.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) struct Suggestion {
    pub directory: Option<PathBuf>,
    pub file_name: Option<String>,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn split_suggestion(suggested: &str, save: bool) -> Suggestion {
    let path = Path::new(suggested.trim());
    if path.as_os_str().is_empty() {
        return Suggestion {
            directory: None,
            file_name: None,
        };
    }
    if path.is_dir() {
        return Suggestion {
            directory: Some(path.to_path_buf()),
            file_name: None,
        };
    }
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf);
    let file_name = if save {
        path.file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty() && name != "." && name != "..")
    } else {
        None
    };
    Suggestion {
        directory,
        file_name,
    }
}

/// Map a dialog process onto [`Picked`].
///
/// `cancel_any_error` is the macOS osascript rule: any non-zero exit is cancel,
/// which matches the previous behavior. Zenity uses exit 1 for cancel and any
/// other failure as unavailable so the in-app field can open.
pub(super) fn process_pick(
    spawned: bool,
    status: Option<i32>,
    stdout: &str,
    cancel_any_error: bool,
) -> Picked {
    if !spawned {
        return Picked::Unavailable;
    }
    let Some(code) = status else {
        return Picked::Unavailable;
    };
    if code == 0 {
        let path = stdout.trim();
        if path.is_empty() {
            Picked::Cancel
        } else {
            Picked::One(PathBuf::from(path))
        }
    } else if cancel_any_error || code == 1 {
        Picked::Cancel
    } else {
        Picked::Unavailable
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn pick_zenity(kind: PickKind, title: &str, suggested: &str) -> Picked {
    let mut command = Command::new("zenity");
    command.arg("--file-selection").arg("--title").arg(title);
    match kind {
        PickKind::SaveFile => {
            command.arg("--save").arg("--filename").arg(suggested);
        }
        PickKind::Folder => {
            command.arg("--directory").arg("--filename").arg(suggested);
        }
        PickKind::OpenFile => {
            command
                .arg("--filename")
                .arg(suggested)
                .arg("--file-filter")
                .arg("SQL dump | *.sql");
        }
        PickKind::OpenAny => {
            command.arg("--filename").arg(suggested);
        }
    }
    match command.output() {
        Ok(output) => process_pick(
            true,
            output.status.code(),
            &String::from_utf8_lossy(&output.stdout),
            false,
        ),
        Err(_) => Picked::Unavailable,
    }
}

#[cfg(target_os = "windows")]
fn pick_windows(kind: PickKind, title: &str, suggested: &str) -> Picked {
    let suggestion = split_suggestion(suggested, matches!(kind, PickKind::SaveFile));
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(directory) = suggestion.directory {
        dialog = dialog.set_directory(directory);
    }
    if let Some(name) = suggestion.file_name {
        dialog = dialog.set_file_name(name);
    }
    let picked = match kind {
        PickKind::SaveFile => dialog.save_file(),
        PickKind::Folder => dialog.pick_folder(),
        PickKind::OpenFile => dialog.add_filter("SQL dump", &["sql"]).pick_file(),
        PickKind::OpenAny => dialog.pick_file(),
    };
    option_path(picked)
}

#[cfg(target_os = "macos")]
fn pick_macos(kind: PickKind, title: &str, suggested: &str) -> Picked {
    let title = title.replace('"', "\\\"");
    let name = Path::new(suggested)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(suggested)
        .replace('"', "\\\"");
    let script = match kind {
        PickKind::SaveFile => format!(
            "POSIX path of (choose file name with prompt \"{title}\" default name \"{name}\")"
        ),
        PickKind::Folder => format!("POSIX path of (choose folder with prompt \"{title}\")"),
        PickKind::OpenFile | PickKind::OpenAny => {
            format!("POSIX path of (choose file with prompt \"{title}\")")
        }
    };
    match Command::new("osascript").args(["-e", &script]).output() {
        Ok(output) => process_pick(
            true,
            output.status.code(),
            &String::from_utf8_lossy(&output.stdout),
            true,
        ),
        Err(_) => Picked::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_suggestion_uses_the_home_directory() {
        let home = user_home();
        assert_eq!(absolute_suggestion(""), home);
        // Path::join uses the platform separator. Windows CI failed when this
        // expected a forward slash under `C:\Users\...`.
        let joined = Path::new(&home).join("dump.sql").display().to_string();
        assert_eq!(absolute_suggestion("dump.sql"), joined);
        let absolute = Path::new(&home).join("already.sql");
        let absolute_text = absolute.display().to_string();
        assert!(
            Path::new(&absolute_text).is_absolute(),
            "home join should be absolute, got {absolute_text}"
        );
        assert_eq!(absolute_suggestion(&absolute_text), absolute_text);
    }

    #[test]
    fn save_suggestion_keeps_the_file_name() {
        let suggestion = split_suggestion("/tmp/exports/customers.csv", true);
        assert_eq!(
            suggestion.directory.as_deref(),
            Some(Path::new("/tmp/exports"))
        );
        assert_eq!(suggestion.file_name.as_deref(), Some("customers.csv"));
        let open = split_suggestion("/tmp/exports/customers.csv", false);
        assert!(open.file_name.is_none());
    }

    #[test]
    fn zenity_cancel_is_not_a_missing_dialog() {
        assert_eq!(process_pick(true, Some(1), "", false), Picked::Cancel);
        assert_eq!(process_pick(true, Some(0), "/tmp/a.sql", false), Picked::One(PathBuf::from("/tmp/a.sql")));
        assert_eq!(process_pick(true, Some(0), "  \n", false), Picked::Cancel);
        assert_eq!(process_pick(false, None, "", false), Picked::Unavailable);
        assert_eq!(process_pick(true, Some(255), "", false), Picked::Unavailable);
        assert_eq!(process_pick(true, None, "", false), Picked::Unavailable);
    }

    #[test]
    fn macos_nonzero_exit_stays_cancel() {
        assert_eq!(process_pick(true, Some(1), "", true), Picked::Cancel);
        assert_eq!(process_pick(false, None, "", true), Picked::Unavailable);
    }
}
