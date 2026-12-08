//! Secure token storage for `gor`.
//!
//! Tokens are stored per host. Without the `keyring` feature they live in
//! `~/.config/gor/hosts.yml` (mode 0600). With the `keyring` feature the OS
//! keyring (service `gor`, account = hostname) is tried first, and
//! `hosts.yml` is used when the keyring has no entry or is unavailable.
//! Tokens already present in `hosts.yml` keep working either way.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::error::GorError;

/// Keyring service name used for every host entry.
#[cfg(feature = "keyring")]
const KEYRING_SERVICE: &str = "gor";

/// Per-host token storage.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HostEntry {
    /// The OAuth access token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// The authenticated user's login name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
}

/// Top-level hosts file structure.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HostsFile {
    /// Host-scoped entries keyed by hostname.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hosts: BTreeMap<String, HostEntry>,
}

/// Returns the path to the hosts file: `~/.config/gor/hosts.yml`.
pub(crate) fn hosts_path() -> Result<PathBuf, GorError> {
    // Allow test override via a thread-local.
    #[cfg(test)]
    {
        let override_path = TEST_PATH.with(|cell| cell.borrow().clone());
        if let Some(path) = override_path {
            return Ok(path);
        }
    }
    let base = dirs::config_dir().ok_or(GorError::Keyring(
        "could not determine config directory".to_string(),
    ))?;
    Ok(base.join("gor").join("hosts.yml"))
}

#[cfg(test)]
std::thread_local! {
    static TEST_PATH: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Whether the OS keyring may be touched. Tests redirect storage to a temp
/// hosts file and must never write to the developer's real keychain.
#[cfg(all(feature = "keyring", test))]
fn keyring_allowed() -> bool {
    TEST_PATH.with(|cell| cell.borrow().is_none())
}

#[cfg(all(feature = "keyring", not(test)))]
const fn keyring_allowed() -> bool {
    true
}

/// Load the hosts file from disk.
fn load_hosts() -> Result<HostsFile, GorError> {
    let path = hosts_path()?;
    if !path.exists() {
        return Ok(HostsFile::default());
    }
    let contents = std::fs::read_to_string(&path).map_err(|e| {
        GorError::Keyring(format!(
            "failed to read hosts file {path}: {e}",
            path = path.display()
        ))
    })?;
    if contents.trim().is_empty() {
        return Ok(HostsFile::default());
    }
    serde_yaml_ng::from_str(&contents).map_err(|e| {
        GorError::Keyring(format!(
            "failed to parse hosts file {path}: {e}",
            path = path.display()
        ))
    })
}

/// Save the hosts file to disk with restrictive permissions.
fn save_hosts(hosts: &HostsFile) -> Result<(), GorError> {
    let path = hosts_path()?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| GorError::Keyring(format!("failed to create config directory: {e}")))?;
    }
    let yaml = serde_yaml_ng::to_string(hosts)
        .map_err(|e| GorError::Keyring(format!("failed to serialize hosts file: {e}")))?;
    std::fs::write(&path, &yaml).map_err(|e| {
        GorError::Keyring(format!(
            "failed to write hosts file {path}: {e}",
            path = path.display()
        ))
    })?;
    set_restrictive_perms(&path)?;
    Ok(())
}

/// Set file permissions to 0600 (owner read/write only).
#[cfg(unix)]
fn set_restrictive_perms(path: &std::path::Path) -> Result<(), GorError> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = std::fs::metadata(path)
        .map_err(|e| {
            GorError::Keyring(format!(
                "failed to stat hosts file {path}: {e}",
                path = path.display()
            ))
        })?
        .permissions();
    perms.set_mode(0o600);
    std::fs::set_permissions(path, perms).map_err(|e| {
        GorError::Keyring(format!(
            "failed to set permissions on hosts file {path}: {e}",
            path = path.display()
        ))
    })?;
    Ok(())
}

#[cfg(not(unix))]
fn set_restrictive_perms(_path: &std::path::Path) -> Result<(), GorError> {
    Ok(())
}

/// The OS keyring entry for `host`.
#[cfg(feature = "keyring")]
fn keyring_entry(host: &str) -> Result<keyring::Entry, GorError> {
    keyring::Entry::new(KEYRING_SERVICE, host)
        .map_err(|e| GorError::Keyring(format!("failed to open keyring entry for {host}: {e}")))
}

/// Store an OAuth token for the given host.
///
/// With the `keyring` feature, the token goes to the OS keyring and any
/// plaintext copy in `hosts.yml` is removed. If the keyring is unavailable,
/// the token is written to `hosts.yml` instead.
///
/// # Errors
///
/// Returns [`GorError::Keyring`] if the file cannot be written.
pub fn set_token(host: &str, token: &str) -> Result<(), GorError> {
    #[cfg(feature = "keyring")]
    if keyring_allowed() {
        let stored = keyring_entry(host).and_then(|entry| {
            entry
                .set_password(token)
                .map_err(|e| GorError::Keyring(format!("failed to store token in keyring: {e}")))
        });
        match stored {
            Ok(()) => {
                let mut hosts = load_hosts()?;
                hosts.hosts.entry(host.to_string()).or_default().token = None;
                return save_hosts(&hosts);
            }
            Err(e) => tracing::warn!("OS keyring unavailable, using hosts.yml: {e}"),
        }
    }
    let mut hosts = load_hosts()?;
    let entry = hosts.hosts.entry(host.to_string()).or_default();
    entry.token = Some(token.to_string());
    save_hosts(&hosts)
}

/// Retrieve an OAuth token for the given host.
///
/// With the `keyring` feature, the OS keyring is checked first. Falls back to
/// `hosts.yml` when the keyring has no entry or cannot be read.
///
/// Returns `Ok(None)` if no token is stored for this host.
///
/// # Errors
///
/// Returns [`GorError::Keyring`] if the file cannot be read.
pub fn get_token(host: &str) -> Result<Option<String>, GorError> {
    #[cfg(feature = "keyring")]
    {
        if keyring_allowed() {
            if let Ok(entry) = keyring_entry(host) {
                match entry.get_password() {
                    Ok(token) => return Ok(Some(token)),
                    Err(keyring::Error::NoEntry) => {}
                    Err(e) => {
                        tracing::debug!("keyring read for {host} failed, trying hosts.yml: {e}");
                    }
                }
            }
        }
    }
    let hosts = load_hosts()?;
    Ok(hosts.hosts.get(host).and_then(|entry| entry.token.clone()))
}

/// Delete an OAuth token for the given host.
///
/// Removes the keyring entry (when the `keyring` feature is enabled) and the
/// token and user recorded in `hosts.yml`.
///
/// # Errors
///
/// Returns [`GorError::Keyring`] if the file cannot be written.
pub fn delete_token(host: &str) -> Result<(), GorError> {
    #[cfg(feature = "keyring")]
    {
        if keyring_allowed() {
            if let Ok(entry) = keyring_entry(host) {
                if let Err(e) = entry.delete_credential() {
                    if !matches!(e, keyring::Error::NoEntry) {
                        tracing::debug!("could not delete keyring entry for {host}: {e}");
                    }
                }
            }
        }
    }
    let mut hosts = load_hosts()?;
    if let Some(entry) = hosts.hosts.get_mut(host) {
        entry.token = None;
        entry.user = None;
    }
    save_hosts(&hosts)
}

/// Store the authenticated user's login name for the given host.
///
/// # Errors
///
/// Returns [`GorError::Keyring`] if the file cannot be written.
pub fn set_user(host: &str, user: &str) -> Result<(), GorError> {
    let mut hosts = load_hosts()?;
    let entry = hosts.hosts.entry(host.to_string()).or_default();
    entry.user = Some(user.to_string());
    save_hosts(&hosts)
}

/// Retrieve the stored user login for the given host.
///
/// # Errors
///
/// Returns [`GorError::Keyring`] if the file cannot be read.
pub fn get_user(host: &str) -> Result<Option<String>, GorError> {
    let hosts = load_hosts()?;
    Ok(hosts.hosts.get(host).and_then(|entry| entry.user.clone()))
}

/// A host name paired with its stored user login.
pub(crate) type KnownHost = (String, Option<String>);

/// Every host recorded in `hosts.yml`, with its stored user login.
///
/// Token values are never returned. Use [`get_token`] to check whether a host
/// has one.
///
/// # Errors
///
/// Returns [`GorError::Keyring`] if the file cannot be read.
pub(crate) fn known_hosts() -> Result<Vec<KnownHost>, GorError> {
    let hosts = load_hosts()?;
    Ok(hosts
        .hosts
        .into_iter()
        .map(|(name, entry)| (name, entry.user))
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod test_support {
    use std::path::PathBuf;

    /// Run `f` with storage redirected to a fresh, empty hosts file.
    pub fn with_temp_hosts<F: FnOnce()>(f: F) {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("gor-test-{}-{}", std::process::id(), id));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("hosts.yml");
        let _ = std::fs::remove_file(&path);
        set_path(Some(path));
        f();
        set_path(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Point storage at `path`, or back at the real location with `None`.
    pub fn set_path(path: Option<PathBuf>) {
        super::TEST_PATH.with(|cell| {
            *cell.borrow_mut() = path;
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::test_support::with_temp_hosts;
    use super::*;

    #[test]
    fn get_token_no_entry_returns_none() {
        with_temp_hosts(|| {
            let result = get_token("gor-test-nonexistent-host.invalid");
            assert!(result.is_ok());
            assert!(result.unwrap().is_none());
        });
    }

    #[test]
    fn set_and_get_token() {
        with_temp_hosts(|| {
            let host = "gor-test-token.invalid";
            set_token(host, "test-token-123").unwrap();
            let token = get_token(host).unwrap();
            assert_eq!(token, Some("test-token-123".to_string()));
        });
    }

    #[test]
    fn delete_token_removes_entry() {
        with_temp_hosts(|| {
            let host = "gor-test-delete.invalid";
            set_token(host, "test-token-456").unwrap();
            delete_token(host).unwrap();
            let token = get_token(host).unwrap();
            assert!(token.is_none());
        });
    }

    #[test]
    fn set_and_get_user() {
        with_temp_hosts(|| {
            let host = "gor-test-user.invalid";
            set_user(host, "testuser").unwrap();
            let user = get_user(host).unwrap();
            assert_eq!(user, Some("testuser".to_string()));
        });
    }

    #[test]
    fn known_hosts_lists_recorded_hosts_without_tokens() {
        with_temp_hosts(|| {
            set_token("gor-test-known.invalid", "secret-value").unwrap();
            set_user("gor-test-known.invalid", "octo").unwrap();
            let hosts = known_hosts().unwrap();
            assert_eq!(
                hosts,
                vec![(
                    "gor-test-known.invalid".to_string(),
                    Some("octo".to_string())
                )]
            );
        });
    }
}
