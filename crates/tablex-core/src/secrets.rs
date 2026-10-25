//! Connection secrets kept out of `connections.json`.
//!
//! Linux (and tests) use a mode-0600 `keychain.json` beside the connection
//! file. macOS uses `security` generic passwords (`-s TableX`). The `keyring`
//! crate is intentionally not a dependency.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(target_os = "macos")]
use std::process::Command;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{ConnectionConfig, PasswordStorage};

#[cfg(target_os = "macos")]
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
    #[cfg(target_os = "macos")]
    {
        if let Some(secret) = load_macos(account) {
            return Some(secret);
        }
    }
    load_file(store_path, account)
}

pub fn store(store_path: &Path, account: &str, secret: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        if store_macos(account, secret) {
            return true;
        }
    }
    store_file(store_path, account, secret)
}

pub fn delete(store_path: &Path, account: &str) {
    #[cfg(target_os = "macos")]
    {
        delete_macos(account);
    }
    delete_file(store_path, account);
}

#[cfg(target_os = "macos")]
fn load_macos(account: &str) -> Option<String> {
    let output = Command::new("security")
        .args(["find-generic-password", "-s", SERVICE, "-a", account, "-w"])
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

#[cfg(target_os = "macos")]
fn store_macos(account: &str, secret: &str) -> bool {
    Command::new("security")
        .args([
            "add-generic-password",
            "-U",
            "-s",
            SERVICE,
            "-a",
            account,
            "-w",
            secret,
        ])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn delete_macos(account: &str) {
    let _ = Command::new("security")
        .args(["delete-generic-password", "-s", SERVICE, "-a", account])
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
    if fs::write(path, text).is_err() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    true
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
}
