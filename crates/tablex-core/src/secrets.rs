//! Connection secrets kept out of `connections.json`.
//!
//! macOS uses `security` generic passwords (`-s TableX`). Linux uses `secret-tool`
//! (FreeDesktop Secret Service), falling back to mode-0600 `keychain.json`.
//! Windows uses `Windows.Security.Credentials.PasswordVault`, falling back to `keychain.json`.
//! The `keyring` crate is intentionally not a dependency.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
use std::process::Command;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{ConnectionConfig, PasswordStorage};

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
#[allow(dead_code)]
const SERVICE: &str = "TableX";

#[derive(Clone, Copy)]
pub enum SecretSlot {
    Password,
    SshPassword,
    SshPassphrase,
}

pub fn account(id: Uuid, slot: SecretSlot) -> String {
    let id = id.to_string();
    match slot {
        SecretSlot::Password => id,
        SecretSlot::SshPassword => format!("{id}#ssh"),
        SecretSlot::SshPassphrase => format!("{id}#phrase"),
    }
}

pub fn keychain_path(store_path: &Path) -> PathBuf {
    store_path.with_file_name("keychain.json")
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct KeychainFile {
    #[serde(default)]
    secrets: BTreeMap<String, String>,
}

pub fn hydrate_connection(store_path: &Path, config: &mut ConnectionConfig) {
    if config.password_storage != PasswordStorage::Keychain {
        return;
    }
    fill(
        store_path,
        config.id,
        SecretSlot::Password,
        &mut config.password,
    );
    fill(
        store_path,
        config.id,
        SecretSlot::SshPassword,
        &mut config.ssh_password,
    );
    fill(
        store_path,
        config.id,
        SecretSlot::SshPassphrase,
        &mut config.ssh_passphrase,
    );
}

fn fill(store_path: &Path, id: Uuid, slot: SecretSlot, field: &mut String) {
    if !field.is_empty() {
        return;
    }
    if let Some(secret) = load(store_path, &account(id, slot)) {
        *field = secret;
    }
}

/// Write or delete secrets for this connection. Empty fields remove the item.
/// Switching away from Keychain deletes every slot.
pub fn sync_keychain(store_path: &Path, config: &ConnectionConfig) -> bool {
    if config.password_storage != PasswordStorage::Keychain {
        delete_connection_secrets(store_path, config.id);
        return true;
    }
    let mut ok = true;
    ok &= write_or_delete(
        store_path,
        &account(config.id, SecretSlot::Password),
        &config.password,
    );
    ok &= write_or_delete(
        store_path,
        &account(config.id, SecretSlot::SshPassword),
        &config.ssh_password,
    );
    ok &= write_or_delete(
        store_path,
        &account(config.id, SecretSlot::SshPassphrase),
        &config.ssh_passphrase,
    );
    ok
}

pub fn delete_connection_secrets(store_path: &Path, id: Uuid) {
    for slot in [
        SecretSlot::Password,
        SecretSlot::SshPassword,
        SecretSlot::SshPassphrase,
    ] {
        delete(store_path, &account(id, slot));
    }
}

fn write_or_delete(store_path: &Path, account: &str, secret: &str) -> bool {
    if secret.is_empty() {
        delete(store_path, account);
        true
    } else {
        store(store_path, account, secret)
    }
}

pub fn load(store_path: &Path, account: &str) -> Option<String> {
    #[cfg(not(test))]
    #[cfg(target_os = "macos")]
    {
        if let Some(secret) = load_macos(account) {
            return Some(secret);
        }
    }
    #[cfg(not(test))]
    #[cfg(target_os = "linux")]
    {
        if let Some(secret) = load_linux(account) {
            return Some(secret);
        }
    }
    #[cfg(not(test))]
    #[cfg(target_os = "windows")]
    {
        if let Some(secret) = load_windows(account) {
            return Some(secret);
        }
    }
    load_file(store_path, account)
}

pub fn store(store_path: &Path, account: &str, secret: &str) -> bool {
    #[cfg(not(test))]
    #[cfg(target_os = "macos")]
    {
        if store_macos(account, secret) {
            return true;
        }
    }
    #[cfg(not(test))]
    #[cfg(target_os = "linux")]
    {
        if store_linux(account, secret) {
            return true;
        }
    }
    #[cfg(not(test))]
    #[cfg(target_os = "windows")]
    {
        if store_windows(account, secret) {
            return true;
        }
    }
    store_file(store_path, account, secret)
}

pub fn delete(store_path: &Path, account: &str) {
    #[cfg(not(test))]
    #[cfg(target_os = "macos")]
    {
        delete_macos(account);
    }
    #[cfg(not(test))]
    #[cfg(target_os = "linux")]
    {
        delete_linux(account);
    }
    #[cfg(not(test))]
    #[cfg(target_os = "windows")]
    {
        delete_windows(account);
    }
    delete_file(store_path, account);
}

#[allow(dead_code)]
#[cfg(target_os = "macos")]
fn load_macos(account: &str) -> Option<String> {
    let output = Command::new("security")
        .args(["find-generic-password", "-s", SERVICE, "-a", account, "-g"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    parse_macos_security_g_password(&stderr)
}

#[allow(dead_code)]
fn parse_macos_security_g_password(stderr: &str) -> Option<String> {
    for line in stderr.lines() {
        let Some(rest) = line.trim_start().strip_prefix("password: ") else {
            continue;
        };
        let rest = rest.trim();
        if let Some(hex_and_tail) = rest.strip_prefix("0x") {
            let hex: String = hex_and_tail
                .chars()
                .take_while(|c| c.is_ascii_hexdigit())
                .collect();
            if hex.len() % 2 != 0 {
                return None;
            }
            let mut bytes = Vec::with_capacity(hex.len() / 2);
            for pair in hex.as_bytes().chunks_exact(2) {
                let s = std::str::from_utf8(pair).ok()?;
                bytes.push(u8::from_str_radix(s, 16).ok()?);
            }
            let decoded = String::from_utf8(bytes).ok()?;
            return if decoded.is_empty() {
                None
            } else {
                Some(decoded)
            };
        }
        if rest.starts_with('"') && rest.ends_with('"') && rest.len() >= 2 {
            let inner = &rest[1..rest.len() - 1];
            return if inner.is_empty() {
                None
            } else {
                Some(inner.to_string())
            };
        }
    }
    None
}

#[allow(dead_code)]
#[cfg(target_os = "macos")]
fn store_macos(account: &str, secret: &str) -> bool {
    use std::fmt::Write as _;
    use std::io::Write as _;
    use std::process::Stdio;
    let mut hex = String::with_capacity(secret.len() * 2);
    for byte in secret.as_bytes() {
        let _ = write!(hex, "{byte:02x}");
    }
    let escaped_account = account.replace('\\', "\\\\").replace('"', "\\\"");
    let mut child = match Command::new("security")
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return false,
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(
            stdin,
            "add-generic-password -U -s \"{SERVICE}\" -a \"{escaped_account}\" -X {hex}"
        );
    }
    child.wait().map(|status| status.success()).unwrap_or(false)
}

#[allow(dead_code)]
#[cfg(target_os = "macos")]
fn delete_macos(account: &str) {
    let _ = Command::new("security")
        .args(["delete-generic-password", "-s", SERVICE, "-a", account])
        .status();
}

#[allow(dead_code)]
#[cfg(target_os = "linux")]
fn load_linux(account: &str) -> Option<String> {
    let output = Command::new("secret-tool")
        .args(["lookup", "service", SERVICE, "account", account])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let secret = text.trim_end_matches(['\n', '\r']);
    if secret.is_empty() {
        None
    } else {
        Some(secret.to_string())
    }
}

#[allow(dead_code)]
#[cfg(target_os = "linux")]
fn store_linux(account: &str, secret: &str) -> bool {
    use std::io::Write;
    use std::process::Stdio;
    let label = format!("{SERVICE} ({account})");
    let mut child = match Command::new("secret-tool")
        .args([
            "store",
            &format!("--label={label}"),
            "service",
            SERVICE,
            "account",
            account,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return false,
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(secret.as_bytes());
    }
    child.wait().map(|status| status.success()).unwrap_or(false)
}

#[allow(dead_code)]
#[cfg(target_os = "linux")]
fn delete_linux(account: &str) {
    let _ = Command::new("secret-tool")
        .args(["clear", "service", SERVICE, "account", account])
        .status();
}

#[allow(dead_code)]
#[cfg(target_os = "windows")]
fn load_windows(account: &str) -> Option<String> {
    let escaped_account = account.replace('\'', "''");
    let script = format!(
        "$v = New-Object Windows.Security.Credentials.PasswordVault; try {{ $c = $v.Retrieve('{SERVICE}', '{escaped_account}'); $c.RetrievePassword(); [Console]::Out.Write($c.Password) }} catch {{ exit 1 }}"
    );
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let secret = text.trim_end_matches(['\n', '\r']);
    if secret.is_empty() {
        None
    } else {
        Some(secret.to_string())
    }
}

#[allow(dead_code)]
#[cfg(target_os = "windows")]
fn store_windows(account: &str, secret: &str) -> bool {
    use std::io::Write;
    use std::process::Stdio;
    let escaped_account = account.replace('\'', "''");
    let script = format!(
        "$s = [Console]::In.ReadToEnd(); $v = New-Object Windows.Security.Credentials.PasswordVault; $c = New-Object Windows.Security.Credentials.PasswordCredential('{SERVICE}', '{escaped_account}', $s); $v.Add($c)"
    );
    let mut child = match Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => return false,
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(secret.as_bytes());
    }
    child.wait().map(|status| status.success()).unwrap_or(false)
}

#[allow(dead_code)]
#[cfg(target_os = "windows")]
fn delete_windows(account: &str) {
    let escaped_account = account.replace('\'', "''");
    let script = format!(
        "$v = New-Object Windows.Security.Credentials.PasswordVault; try {{ $c = $v.Retrieve('{SERVICE}', '{escaped_account}'); $v.Remove($c) }} catch {{}}"
    );
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status();
}

fn load_file(store_path: &Path, account: &str) -> Option<String> {
    let path = keychain_path(store_path);
    let text = fs::read_to_string(path).ok()?;
    let file: KeychainFile = serde_json::from_str(&text).ok()?;
    file.secrets.get(account).cloned()
}

fn store_file(store_path: &Path, account: &str, secret: &str) -> bool {
    let path = keychain_path(store_path);
    let mut file = read_file(&path);
    file.secrets.insert(account.to_string(), secret.to_string());
    write_file(&path, &file)
}

fn delete_file(store_path: &Path, account: &str) {
    let path = keychain_path(store_path);
    if !path.exists() {
        return;
    }
    let mut file = read_file(&path);
    file.secrets.remove(account);
    let _ = write_file(&path, &file);
}

fn read_file(path: &Path) -> KeychainFile {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_file(path: &Path, file: &KeychainFile) -> bool {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let text = match serde_json::to_string_pretty(file) {
        Ok(text) => text + "\n",
        Err(_) => return false,
    };
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true).mode(0o600);
        if let Ok(mut f) = opts.open(path) {
            return f.write_all(text.as_bytes()).is_ok();
        }
        false
    }
    #[cfg(not(unix))]
    {
        fs::write(path, text).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::EngineKind;

    #[test]
    fn file_keychain_round_trip_and_hydrate() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("connections.json");
        let mut config = ConnectionConfig::new("shop", EngineKind::Postgres);
        config.password_storage = PasswordStorage::Keychain;
        config.password = "db-secret".into();
        config.ssh_password = "ssh-secret".into();
        config.ssh_passphrase = "phrase".into();
        assert!(sync_keychain(&store, &config));
        let saved = fs::read_to_string(keychain_path(&store)).unwrap();
        assert!(saved.contains("db-secret"));

        let mut loaded = config.clone();
        loaded.password.clear();
        loaded.ssh_password.clear();
        loaded.ssh_passphrase.clear();
        hydrate_connection(&store, &mut loaded);
        assert_eq!(loaded.password, "db-secret");
        assert_eq!(loaded.ssh_password, "ssh-secret");
        assert_eq!(loaded.ssh_passphrase, "phrase");

        config.password.clear();
        assert!(sync_keychain(&store, &config));
        assert!(load(&store, &account(config.id, SecretSlot::Password)).is_none());
        assert_eq!(
            load(&store, &account(config.id, SecretSlot::SshPassword)).as_deref(),
            Some("ssh-secret")
        );

        delete_connection_secrets(&store, config.id);
        assert!(load(&store, &account(config.id, SecretSlot::SshPassword)).is_none());
        assert!(load(&store, &account(config.id, SecretSlot::SshPassphrase)).is_none());
    }

    #[test]
    fn parse_macos_security_g_handles_ascii_and_utf8_hex() {
        assert_eq!(
            parse_macos_security_g_password("password: \"plainpass123\"\n").as_deref(),
            Some("plainpass123")
        );
        assert_eq!(
            parse_macos_security_g_password("password: \"qa p@ss\"w0rd\"\n").as_deref(),
            Some("qa p@ss\"w0rd")
        );
        assert_eq!(
            parse_macos_security_g_password(
                "password: 0x70C3A4737377C3B67264  \"p\\303\\244ssw\\303\\266rd\"\n"
            )
            .as_deref(),
            Some("pässwörd")
        );
        assert_eq!(parse_macos_security_g_password("password: \"\"\n"), None);
    }
}
