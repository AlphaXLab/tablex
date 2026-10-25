//! Native save / open dialogs. Linux uses zenity, macOS uses osascript.
//!
//! The import file list uses [`pick_csv_files`], which is the same `rfd` call
//! on Linux, macOS, and Windows.

use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) enum PickKind {
    SaveFile,
    Folder,
    OpenFile,
    /// Any file (SSL keys, certs, SQLite databases).
    OpenAny,
}

/// Multi-select delimited files. Filters are `csv`, `tsv`, and `txt`.
///
/// `rfd` opens the native dialog on Windows as well as macOS and Linux, so
/// this does not go through zenity or osascript.
pub(super) fn pick_csv_files() -> Option<Vec<PathBuf>> {
    rfd::FileDialog::new()
        .set_title("Add files")
        .add_filter("Delimited text", &["csv", "tsv", "txt"])
        .pick_files()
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
