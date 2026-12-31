//! Shared building blocks for the rpak and rmod registry servers: accounts and API tokens,
//! the scopes packages are named in, and storage of package archives.
//!
//! Each registry server is self-contained, with its own database and storage, so that it can
//! be hosted on its own. This crate defines the parts every registry needs as traits
//! ([`AccountStore`], [`BlobStore`]) with in-memory implementations for tests. With the
//! `surrealdb` feature, [`surreal`] adds the SurrealDB backend and schema migrations.
//!
//! People sign in with identity providers ([`signin`], feature `signin`; WorkOS with the
//! `workos` feature), from the pages of [`web`] (feature `web`), which also manage API
//! tokens. Accounts made on the server itself need neither.

pub mod accounts;
pub mod auth;
#[cfg(any(feature = "signin", feature = "surrealdb"))]
mod future;
pub mod scopes;
#[cfg(feature = "signin")]
pub mod signin;
pub mod storage;
#[cfg(feature = "surrealdb")]
pub mod surreal;
#[cfg(feature = "web")]
pub mod web;

pub use accounts::{
    AccountStore, ApiToken, Identity, MemoryAccountStore, NewToken, ProviderSession, Session,
    Ticket, TokenId, User, UserId, authenticate, issue_token,
};
pub use auth::{Grant, Permission, TOKEN_PREFIX, TokenHash, TokenSecret, random_secret};
pub use scopes::{ReservedNames, Scope, ScopeMember, ScopeRole};
#[cfg(not(target_family = "wasm"))]
pub use storage::FsBlobStore;
pub use storage::{BlobKey, BlobStore, InvalidBlobKey, MemoryBlobStore};

use std::fmt;

/// Error returned by a store (such as an [`AccountStore`]).
#[derive(Debug)]
pub enum StoreError {
    /// The change conflicts with what is stored, such as a login or name already taken.
    Conflict(String),
    /// The backend failed, such as a lost database connection.
    Backend(Box<dyn std::error::Error + Send + Sync>),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict(message) => f.write_str(message),
            Self::Backend(source) => write!(f, "store failed: {source}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Backend(source) => Some(source.as_ref()),
            Self::Conflict(_) => None,
        }
    }
}
