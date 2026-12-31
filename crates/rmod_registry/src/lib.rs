//! Web server for the rmod registry, where rmod packages are published and downloaded.
//!
//! [`router`] serves the API described in [`rmod_api`] and the pages of [`web`] over a
//! [`Registry`]: accounts, the site's tokens and sessions, and blob storage from
//! [`registry_core`], and a [`PackageStore`] for mods. The `rmod_registry`
//! binary runs it over SurrealDB ([`surreal`]) and a storage directory; tests use the
//! in-memory stores.

pub mod api;
pub mod store;
pub mod surreal;
pub mod web;

pub use api::{ApiError, Registry, router, router_with_accounts_server};
pub use store::{
    MemoryPackageStore, PackageStore, PublishError, SearchPage, VersionRecord, YankError,
};
pub use surreal::SurrealPackageStore;
