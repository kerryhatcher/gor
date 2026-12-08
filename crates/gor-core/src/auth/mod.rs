//! Authentication module for `gor`.
//!
//! Handles login, logout, status, and token management.
//! Uses the OAuth device flow for authentication.

pub mod device;
pub mod store;
pub mod token;
