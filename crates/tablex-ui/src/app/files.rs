//! Native save / open dialogs. Linux uses zenity, macOS uses osascript.
//!
//! The import file list uses [`pick_import_files`], which is the same `rfd` call
//! on Linux, macOS, and Windows.

use std::path::{Path, PathBuf};
#[cfg(not(target_os = "windows"))]
use std::process::Command;

use tablex_core::SourceKind;

pub(super) enum PickKind {
    SaveFile,
    Folder,
    OpenFile,
    /// Any file (SSL keys, certs, SQLite databases).
    OpenAny,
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

pub(super) fn pick_path(kind: PickKind, title: &str, suggested: &str) -> Option<PathBuf> {
    let suggested = absolute_suggestion(suggested);
    #[cfg(target_os = "macos")]
    {
        pick_macos(kind, title, &suggested)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = (kind, title, suggested);
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        pick_zenity(kind, title, &suggested)
    }
}

fn absolute_suggestion(suggested: &str) -> String {
    let trimmed = suggested.trim();
    if trimmed.is_empty() {
        return std::env::var("HOME").unwrap_or_else(|_| ".".into());
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        trimmed.to_string()
    } else {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        format!("{home}/{trimmed}")
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn pick_zenity(kind: PickKind, title: &str, suggested: &str) -> Option<PathBuf> {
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
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8(output.stdout).ok()?;
    let path = path.trim();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

#[cfg(target_os = "macos")]
fn pick_macos(kind: PickKind, title: &str, suggested: &str) -> Option<PathBuf> {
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
    let output = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8(output.stdout).ok()?;
    let path = path.trim();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}
