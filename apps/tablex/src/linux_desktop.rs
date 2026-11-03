//! Linux desktop integration: make the dock / taskbar show the TableX logo.
//!
//! GNOME 45+ (and most Wayland compositors) ignore the `_NET_WM_ICON` window
//! property. They look up a `.desktop` entry whose file name matches the
//! Wayland `app_id`, or whose `StartupWMClass` matches the X11 `WM_CLASS`, and
//! use that entry's `Icon=`. A bare binary from a tarball or `cargo build` has
//! no such entry, so the dock shows a generic gear.
//!
//! On every launch we make sure the user has one: `tablex.desktop` in
//! `$XDG_DATA_HOME/applications` pointing at the running executable, plus the
//! hicolor PNG icons. An existing entry that already launches this binary with
//! our icon and window class is left alone; otherwise files are only written
//! when their content differs. When a system launcher (e.g. from the .deb)
//! already runs this binary, no user entry is written, and a stale user-level
//! `tablex.desktop` that would shadow it is removed. The work runs on a
//! background thread, and every failure is logged and ignored.
//! Set `TABLEX_NO_DESKTOP_INTEGRATION=1` to opt out.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Wayland `app_id` and X11 `WM_CLASS` class. Must match the desktop file
/// name (`tablex.desktop`) and its `StartupWMClass=`.
pub const APP_ID: &str = "tablex";

const DESKTOP_FILE: &str = "tablex.desktop";
const ICON_NAME: &str = "tablex";

const ICONS: &[(u32, &[u8])] = &[
    (
        16,
        include_bytes!("../../../assets/icons/linux/tablex-16.png"),
    ),
    (
        24,
        include_bytes!("../../../assets/icons/linux/tablex-24.png"),
    ),
    (
        32,
        include_bytes!("../../../assets/icons/linux/tablex-32.png"),
    ),
    (
        48,
        include_bytes!("../../../assets/icons/linux/tablex-48.png"),
    ),
    (
        64,
        include_bytes!("../../../assets/icons/linux/tablex-64.png"),
    ),
    (
        128,
        include_bytes!("../../../assets/icons/linux/tablex-128.png"),
    ),
    (
        256,
        include_bytes!("../../../assets/icons/linux/tablex-256.png"),
    ),
    (
        512,
        include_bytes!("../../../assets/icons/linux/tablex-512.png"),
    ),
];

/// Kick off desktop integration without delaying startup.
pub fn ensure_installed_in_background() {
    if std::env::var_os("TABLEX_NO_DESKTOP_INTEGRATION").is_some_and(|v| !v.is_empty() && v != "0")
    {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("tablex-desktop-integration".into())
        .spawn(|| {
            if let Err(err) = ensure_installed() {
                eprintln!("tablex: desktop integration skipped: {err}");
            }
        });
    if let Err(err) = spawned {
        eprintln!("tablex: desktop integration skipped: {err}");
    }
}

fn ensure_installed() -> Result<(), String> {
    let exe = launcher_path().ok_or("could not determine the executable path")?;
    let data_home = data_home().ok_or("neither XDG_DATA_HOME nor HOME is set")?;

    // A system install (the .deb, or install.sh --system) already points at
    // this binary: no need for a duplicate user entry. A user-level
    // tablex.desktop still shadows it in the XDG lookup, though, so a stale one
    // (old window class, wrong icon, or a binary that moved) would keep the
    // dock showing a gear. Remove it and let the system entry win.
    if system_entry_matches(&exe, &data_home) {
        let apps_dir = data_home.join("applications");
        match remove_stale_user_entry(&apps_dir.join(DESKTOP_FILE), &exe) {
            Ok(true) => run_quietly(
                "update-desktop-database",
                &["-q".as_ref(), apps_dir.as_os_str()],
            ),
            Ok(false) => {}
            Err(err) => return Err(format!("could not remove stale launcher: {err}")),
        }
        return Ok(());
    }

    let mut icons_changed = false;
    let mut icon_errors = Vec::new();
    for (size, png) in ICONS {
        let path = data_home
            .join("icons/hicolor")
            .join(format!("{size}x{size}"))
            .join("apps")
            .join(format!("{ICON_NAME}.png"));
        match write_if_changed(&path, png) {
            Ok(changed) => icons_changed |= changed,
            Err(err) => icon_errors.push(format!("{}: {err}", path.display())),
        }
    }
    if let Some(first) = icon_errors.first() {
        eprintln!(
            "tablex: could not write {} of {} launcher icons (first: {first})",
            icon_errors.len(),
            ICONS.len()
        );
    }

    let apps_dir = data_home.join("applications");
    let desktop_path = apps_dir.join(DESKTOP_FILE);
    let desktop_changed =
        if fs::read_to_string(&desktop_path).is_ok_and(|text| entry_is_current(&text, &exe)) {
            false
        } else {
            write_if_changed(&desktop_path, desktop_entry(&exe).as_bytes())
                .map_err(|err| format!("could not write {}: {err}", desktop_path.display()))?
        };

    // Only refresh an icon cache that already exists: creating one in the
    // user's hicolor dir can later hide other apps' icons when it goes stale.
    let icon_cache = data_home.join("icons/hicolor/icon-theme.cache");
    if icons_changed && icon_cache.is_file() {
        run_quietly(
            "gtk-update-icon-cache",
            &[
                "-q".as_ref(),
                "-t".as_ref(),
                "-f".as_ref(),
                data_home.join("icons/hicolor").as_os_str(),
            ],
        );
    }
    if desktop_changed {
        run_quietly(
            "update-desktop-database",
            &["-q".as_ref(), apps_dir.as_os_str()],
        );
    }
    Ok(())
}

/// Path the launcher should run. An AppImage's mount path changes per launch,
/// so prefer the AppImage file itself.
fn launcher_path() -> Option<PathBuf> {
    if let Some(appimage) = std::env::var_os("APPIMAGE").map(PathBuf::from) {
        if appimage.is_absolute() && appimage.is_file() {
            return Some(appimage);
        }
    }
    let exe = std::env::current_exe().ok()?;
    // Rebuilt or deleted under us: /proc/self/exe reports "… (deleted)".
    if exe.to_string_lossy().ends_with(" (deleted)") || !exe.is_file() {
        return None;
    }
    Some(exe)
}

fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|home| home.join(".local/share"))
        })
}

/// True when a `tablex.desktop` in `$XDG_DATA_DIRS` (not the user's own data
/// dir) already launches `exe`.
fn system_entry_matches(exe: &Path, data_home: &Path) -> bool {
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.split(':')
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute() && dir != data_home)
        .filter_map(|dir| fs::read_to_string(dir.join("applications").join(DESKTOP_FILE)).ok())
        .any(|text| entry_is_current(&text, exe))
}

/// Delete the user's `tablex.desktop` at `path` unless it is current for
/// `exe` (see [`entry_is_current`]). Returns whether a file was removed. A
/// missing file is fine. Only called when a system entry already covers `exe`.
fn remove_stale_user_entry(path: &Path, exe: &Path) -> std::io::Result<bool> {
    let text = match fs::read(path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    if entry_is_current(&text, exe) {
        return Ok(false);
    }
    fs::remove_file(path)?;
    eprintln!(
        "tablex: removed stale launcher {} (the system launcher is used instead)",
        path.display()
    );
    Ok(true)
}

/// First argument of the `Exec=` key in the `[Desktop Entry]` group, unquoted.
fn exec_program(desktop: &str) -> Option<String> {
    entry_value(desktop, "Exec").map(|value| first_exec_arg(&value))
}

/// Unescaped value of `key` in the `[Desktop Entry]` group.
fn entry_value(desktop: &str, key: &str) -> Option<String> {
    let mut in_entry = false;
    for line in desktop.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some(rest) = line.strip_prefix(key).map(str::trim_start) else {
            continue;
        };
        if let Some(value) = rest.strip_prefix('=') {
            return Some(unescape_string_value(value.trim()));
        }
    }
    None
}

/// An existing entry (ours, from install.sh, or hand-made) is good enough when
/// it launches this binary and maps the window to our icon.
fn entry_is_current(desktop: &str, exe: &Path) -> bool {
    exec_program(desktop).is_some_and(|prog| launches(&prog, exe))
        && entry_value(desktop, "Icon").as_deref() == Some(ICON_NAME)
        && entry_value(desktop, "StartupWMClass").as_deref() == Some(APP_ID)
}

/// Whether the `Exec=` program `prog` is the binary `exe`: same path, same file
/// through symlinks (e.g. /usr/bin/tablex -> /opt/tablex/tablex), or a bare
/// name that resolves to it on `$PATH`.
fn launches(prog: &str, exe: &Path) -> bool {
    let same = |candidate: &Path| {
        candidate == exe
            || matches!(
                (fs::canonicalize(candidate), fs::canonicalize(exe)),
                (Ok(a), Ok(b)) if a == b
            )
    };
    if prog.contains('/') {
        return same(Path::new(prog));
    }
    !prog.is_empty()
        && std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(prog))
                .find(|candidate| candidate.is_file())
                .is_some_and(|candidate| same(&candidate))
        })
}

fn unescape_string_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn first_exec_arg(exec: &str) -> String {
    let mut chars = exec.chars().peekable();
    let mut out = String::new();
    if chars.peek() == Some(&'"') {
        chars.next();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => {
                    if let Some(next) = chars.next() {
                        out.push(next);
                    }
                }
                _ => out.push(c),
            }
        }
    } else {
        out.extend(chars.take_while(|c| !c.is_whitespace()));
    }
    out.replace("%%", "%")
}

/// Quote a path for `Exec=` per the Desktop Entry spec: wrap in double quotes,
/// backslash-escape `"` `` ` `` `$` `\` inside them, double `%`, then apply the
/// string-value escaping (so each `\` is written as `\\`).
fn quote_exec_arg(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut quoted = String::with_capacity(raw.len() + 2);
    quoted.push('"');
    for c in raw.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            '\n' | '\r' => quoted.push(' '),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\")
}

fn desktop_entry(exe: &Path) -> String {
    let exec = quote_exec_arg(exe);
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=TableX\n\
         GenericName=Database client\n\
         Comment=Native database client for PostgreSQL, MySQL, SQLite, SQL Server, and Redis\n\
         Exec={exec}\n\
         Icon={ICON_NAME}\n\
         Terminal=false\n\
         Categories=Development;Database;\n\
         Keywords=sql;postgres;mysql;sqlite;redis;\n\
         StartupNotify=true\n\
         StartupWMClass={APP_ID}\n\
         X-TableX-Generated=true\n"
    )
}

/// Atomically replace `path` with `bytes` unless it already has them.
/// Returns whether anything was written.
fn write_if_changed(path: &Path, bytes: &[u8]) -> std::io::Result<bool> {
    if fs::read(path).is_ok_and(|existing| existing == bytes) {
        return Ok(false);
    }
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::other("path has no parent"))?;
    fs::create_dir_all(dir)?;
    let file_name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("path has no file name"))?;
    let tmp = dir.join(format!(
        ".{}.{}.tmp",
        file_name.to_string_lossy(),
        std::process::id()
    ));
    let result = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map(|()| true)
}

fn run_quietly(program: &str, args: &[&std::ffi::OsStr]) {
    use std::process::{Command, Stdio};
    // Missing tools are normal; we are already off the UI thread, so waiting
    // here just reaps the child.
    let _ = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_round_trips_awkward_paths() {
        for raw in [
            "/opt/TableX/bin/tablex",
            "/home/a b/My Apps/tablex",
            "/home/x/100%/ta\"b`l$e\\x",
        ] {
            let entry = desktop_entry(Path::new(raw));
            assert_eq!(exec_program(&entry).as_deref(), Some(raw), "{entry}");
        }
    }

    #[test]
    fn entry_matches_window_class() {
        let entry = desktop_entry(Path::new("/usr/bin/tablex"));
        assert!(entry.contains("\nIcon=tablex\n"));
        assert!(entry.contains(&format!("\nStartupWMClass={APP_ID}\n")));
        assert!(entry.contains("\nExec=\"/usr/bin/tablex\"\n"));
    }

    #[test]
    fn parses_unquoted_exec_in_entry_group_only() {
        let text =
            "[Other]\nExec=/wrong\n[Desktop Entry]\nName=TableX\nExec = /usr/local/bin/tablex %U\n";
        assert_eq!(exec_program(text).as_deref(), Some("/usr/local/bin/tablex"));
    }

    #[test]
    fn stale_entries_are_replaced() {
        let exe = Path::new("/opt/tablex/bin/tablex");
        assert!(entry_is_current(&desktop_entry(exe), exe));
        // Old launcher from before the app_id change.
        let old = desktop_entry(exe).replace("StartupWMClass=tablex", "StartupWMClass=TableX");
        assert!(!entry_is_current(&old, exe));
        // Binary moved.
        assert!(!entry_is_current(
            &desktop_entry(Path::new("/tmp/tablex")),
            exe
        ));
    }

    #[test]
    fn stale_user_entry_is_removed_when_system_entry_exists() {
        let dir = std::env::temp_dir().join(format!("tablex-desktop-stale-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("tablex");
        fs::write(&exe, b"bin").unwrap();
        let entry = dir.join(DESKTOP_FILE);

        // No user entry: nothing to do.
        assert!(!remove_stale_user_entry(&entry, &exe).unwrap());

        // A current entry for this binary is kept.
        fs::write(&entry, desktop_entry(&exe)).unwrap();
        assert!(!remove_stale_user_entry(&entry, &exe).unwrap());
        assert!(entry.is_file());

        let manual = |exec: &Path, wm_class: &str, icon: &str| {
            format!(
                "[Desktop Entry]\nType=Application\nName=TableX\nExec={}\nIcon={icon}\nStartupWMClass={wm_class}\n",
                exec.display()
            )
        };
        for stale in [
            // Hand-made launcher from before the app_id change.
            manual(&exe, "TableX", ICON_NAME),
            // Wrong icon.
            manual(&exe, APP_ID, "/home/me/Downloads/tablex.png"),
            // Binary that no longer exists.
            manual(&dir.join("gone/tablex"), APP_ID, ICON_NAME),
            // Some other binary.
            manual(Path::new("/bin/sh"), APP_ID, ICON_NAME),
        ] {
            fs::write(&entry, &stale).unwrap();
            assert!(remove_stale_user_entry(&entry, &exe).unwrap(), "{stale}");
            assert!(!entry.exists(), "{stale}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn symlinked_exec_counts_as_this_binary() {
        let dir = std::env::temp_dir().join(format!("tablex-desktop-link-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let real = dir.join("tablex-real");
        fs::write(&real, b"bin").unwrap();
        let link = dir.join("tablex");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(entry_is_current(&desktop_entry(&link), &real));
        assert!(!entry_is_current(&desktop_entry(&dir.join("other")), &real));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_if_changed_only_writes_once() {
        let dir = std::env::temp_dir().join(format!("tablex-desktop-test-{}", std::process::id()));
        let path = dir.join("a/b/file.png");
        assert!(write_if_changed(&path, b"one").unwrap());
        assert!(!write_if_changed(&path, b"one").unwrap());
        assert!(write_if_changed(&path, b"two").unwrap());
        assert_eq!(fs::read(&path).unwrap(), b"two");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn embedded_icons_are_pngs() {
        for (_, png) in ICONS {
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
    }
}
