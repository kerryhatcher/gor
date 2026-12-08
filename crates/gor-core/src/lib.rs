//! # gor-core — Core library for the gor GitHub CLI
//!
//! Provides typed operations, client infrastructure, and domain models
//! for the GitHub REST API. Used by the `gor` CLI binary and available
//! as a reusable library for other Rust applications.
//!
//! ## Feature flags
//!
//! - `git` — `repository::detect_remote` reads the current directory's git
//!   remote through `gix`. Off by default.
//! - `keyring` — store tokens in the OS keyring, falling back to
//!   `~/.config/gor/hosts.yml`. Off by default; without it tokens live only in
//!   `hosts.yml` (mode 0600).

#![deny(missing_docs)]
#![deny(unsafe_code)]

pub mod auth;
pub mod client;
pub mod config;
pub mod error;
pub mod host;
pub mod keyring_store;
pub mod repository;

pub mod cache;
pub mod keys;
pub mod label;
pub mod org;
pub mod project;
pub mod search;
pub mod secret;
pub mod util;
pub mod variable;
pub mod workflow;

/// Convenience re-exports of key types.
pub use client::Client;
pub use error::GorError;
pub use repository::RepoSplit;
