//! Read access to credentials already stored on this machine.
//!
//! These helpers let other tools reuse the login made with `gor auth login`
//! without touching `hosts.yml` or the OS keyring directly. Token values are
//! wrapped in [`Token`], whose `Debug` output is redacted.
//!
//! # Examples
//!
//! ```no_run
//! use gor_core::auth::store::{stored_logins, stored_token};
//!
//! for login in stored_logins()? {
//!     if let Some(token) = stored_token(&login.host)? {
//!         let _ = token.expose();
//!     }
//! }
//! # Ok::<(), gor_core::error::GorError>(())
//! ```

use crate::error::GorError;
use crate::keyring_store;

/// An OAuth token.
///
/// `Debug` prints `Token(***)`, so the value does not leak into logs or
/// panic messages. Use [`Token::expose`] to read it.
///
/// # Examples
///
/// ```
/// use gor_core::auth::store::Token;
///
/// let token = Token::new("ghp_example");
/// assert_eq!(token.expose(), "ghp_example");
/// assert_eq!(format!("{token:?}"), "Token(***)");
/// ```
#[derive(Clone)]
pub struct Token(String);

impl Token {
    /// Wrap a raw token string.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The raw token value. Treat it as a secret.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(***)")
    }
}

/// A host that has a stored login. Carries no token value.
///
/// # Examples
///
/// ```no_run
/// use gor_core::auth::store::stored_logins;
///
/// let logins = stored_logins()?;
/// if let Some(first) = logins.first() {
///     println!("{} as {:?}", first.host, first.user);
/// }
/// # Ok::<(), gor_core::error::GorError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct StoredLogin {
    /// The hostname, for example `github.com` or a GHES host.
    pub host: String,
    /// The login name recorded at sign-in, if known.
    pub user: Option<String>,
}

/// Look up the stored token for `host`.
///
/// Returns `Ok(None)` when the host has no token.
///
/// # Errors
///
/// Returns [`GorError::Keyring`] if the credential store cannot be read.
///
/// # Examples
///
/// ```no_run
/// use gor_core::auth::store::stored_token;
///
/// if let Some(token) = stored_token("github.com")? {
///     println!("have a token ({} bytes)", token.expose().len());
/// }
/// # Ok::<(), gor_core::error::GorError>(())
/// ```
pub fn stored_token(host: &str) -> Result<Option<Token>, GorError> {
    Ok(keyring_store::get_token(host)?.map(Token::new))
}

/// List every host that has a stored token.
///
/// Hosts are returned in alphabetical order. Token values are never included.
///
/// # Errors
///
/// Returns [`GorError::Keyring`] if the credential store cannot be read.
///
/// # Examples
///
/// ```no_run
/// use gor_core::auth::store::stored_logins;
///
/// for login in stored_logins()? {
///     println!("{} {}", login.host, login.user.unwrap_or_default());
/// }
/// # Ok::<(), gor_core::error::GorError>(())
/// ```
pub fn stored_logins() -> Result<Vec<StoredLogin>, GorError> {
    let mut logins = Vec::new();
    for (host, user) in keyring_store::known_hosts()? {
        if keyring_store::get_token(&host)?.is_some() {
            logins.push(StoredLogin { host, user });
        }
    }
    Ok(logins)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::keyring_store::test_support::with_temp_hosts;

    const SECRET: &str = "ghp_super_secret_value_123";

    #[test]
    fn token_debug_never_prints_value() {
        let token = Token::new(SECRET);
        let debug = format!("{token:?}");
        assert_eq!(debug, "Token(***)");
        assert!(!debug.contains(SECRET));
    }

    #[test]
    fn token_debug_inside_structs_is_redacted() {
        let debug = format!("{:?}", Some(Token::new(SECRET)));
        assert!(!debug.contains(SECRET));
        assert!(debug.contains("Token(***)"));
    }

    #[test]
    fn token_expose_returns_raw_value() {
        assert_eq!(Token::new(SECRET).expose(), SECRET);
        assert_eq!(Token::new(String::from("abc")).expose(), "abc");
    }

    #[test]
    fn stored_token_none_when_host_unknown() {
        with_temp_hosts(|| {
            let token = stored_token("gor-test-store-missing.invalid").unwrap();
            assert!(token.is_none());
        });
    }

    #[test]
    fn stored_token_reads_token_saved_by_keyring_store() {
        with_temp_hosts(|| {
            let host = "gor-test-store-roundtrip.invalid";
            keyring_store::set_token(host, SECRET).unwrap();
            let token = stored_token(host).unwrap().expect("token present");
            assert_eq!(token.expose(), SECRET);
        });
    }

    #[test]
    fn stored_token_reads_legacy_hosts_yml_entry() {
        with_temp_hosts(|| {
            let path = keyring_store::hosts_path().unwrap();
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let yaml = format!(
                "hosts:\n  gor-test-legacy.invalid:\n    token: {SECRET}\n    user: legacy\n"
            );
            std::fs::write(&path, yaml).unwrap();
            let token = stored_token("gor-test-legacy.invalid").unwrap();
            assert_eq!(token.map(|t| t.expose().to_string()), Some(SECRET.into()));
        });
    }

    #[test]
    fn stored_logins_lists_only_hosts_with_tokens() {
        with_temp_hosts(|| {
            keyring_store::set_token("gor-test-b.invalid", SECRET).unwrap();
            keyring_store::set_user("gor-test-b.invalid", "octo").unwrap();
            keyring_store::set_user("gor-test-a.invalid", "nobody").unwrap();
            let logins = stored_logins().unwrap();
            assert_eq!(
                logins,
                vec![StoredLogin {
                    host: "gor-test-b.invalid".into(),
                    user: Some("octo".into()),
                }]
            );
        });
    }

    #[test]
    fn stored_logins_never_expose_token_value() {
        with_temp_hosts(|| {
            keyring_store::set_token("gor-test-secret.invalid", SECRET).unwrap();
            let logins = stored_logins().unwrap();
            assert_eq!(logins.len(), 1);
            assert!(!format!("{logins:?}").contains(SECRET));
        });
    }

    #[test]
    fn stored_logins_empty_when_no_hosts_file() {
        with_temp_hosts(|| {
            let logins: Vec<StoredLogin> = stored_logins().unwrap();
            assert_eq!(logins, Vec::new());
        });
    }
}
