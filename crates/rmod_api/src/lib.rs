//! Request and response types of the rmod registry HTTP API, shared by the registry server
//! (`rmod_registry`) and its client (`rmod_client`) so that both agree on the wire format.
//!
//! All bodies are JSON except archives, which are sent and received as raw bytes
//! (`application/octet-stream`). Paths are built with the functions in [`paths`].
//!
//! | Method   | Path                                              | Body / response              |
//! |----------|---------------------------------------------------|------------------------------|
//! | `GET`    | `/index/@{scope}/{name}`                          | → [`ModIndex`]               |
//! | `GET`    | `/api/v1/mods?q=&page=`                           | → [`SearchResults`]          |
//! | `GET`    | `/api/v1/mods/@{scope}/{name}`                    | → [`ModDetails`]             |
//! | `PUT`    | `/api/v1/mods`                                    | archive → [`Published`]      |
//! | `GET`    | `/api/v1/mods/@{scope}/{name}/{version}/download` | → archive                    |
//! | `PUT`    | `/api/v1/mods/@{scope}/{name}/{version}/yank`     | → [`Success`]                |
//! | `PUT`    | `/api/v1/mods/@{scope}/{name}/{version}/unyank`   | → [`Success`]                |
//! | `GET`    | `/api/v1/scopes/{scope}`                          | → [`ScopeDetails`]           |
//! | `PUT`    | `/api/v1/scopes/{scope}`                          | → [`Success`]                |
//! | `PUT`    | `/api/v1/scopes/{scope}/members`                  | [`NewMembers`] → [`Success`] |
//! | `DELETE` | `/api/v1/scopes/{scope}/members`                  | [`Members`] → [`Success`]    |
//! | `GET`    | `/api/v1/me`                                      | → [`User`]                   |
//! | `GET`    | `/api/v1/info`                                    | → [`RegistryInfo`]           |
//! | `POST`   | `/api/v1/tokens`                                  | [`TokenExchange`] → [`NewToken`] |
//!
//! Reading needs no authentication. Changes and `/api/v1/me` need an API token, sent as
//! `Authorization: Bearer <token>`. Failures answer with an [`ErrorBody`].
//!
//! Scopes are changed with a token of their own, which starts with `account_`. A registry may leave
//! its accounts and scopes to an accounts server, which its [`RegistryInfo`] names. That server has
//! the same requests for scopes, and `/api/v1/me`, and refuses the registry's tokens. The registry
//! still answers `GET` of a scope.
//!
//! A program gets a token by opening the page [`paths::token_request`] in a browser, with a
//! [`TokenRequest`]. Once the person there allows it, the program exchanges the code it is given.

pub mod paths;

use jiff::Timestamp;
use rmod::{Checksum, Compat, ContentHash};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Every published version of a mod, with what a resolver needs to pick one.
///
/// Served at [`paths::index`], outside `/api/v1`, so that it can also be served as static
/// files from a CDN. Versions are listed oldest first; yanked ones stay listed so that
/// lockfiles naming them still resolve.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModIndex {
    pub name: String,
    pub versions: Vec<IndexVersion>,
}

/// One version in a [`ModIndex`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexVersion {
    pub version: Version,
    /// The mod's own dependencies, from its `rmod.toml`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, VersionReq>,
    /// The runtimes the mod works with, and the versions of each, from its `rmod.toml`.
    #[serde(default, skip_serializing_if = "Compat::is_empty")]
    pub compat: Compat,
    /// Checksum of the archive served by [`paths::download`], to check a download before
    /// unpacking it.
    pub checksum: Checksum,
    /// Content hash of the mod's files, which identifies the mod in lockfiles.
    pub content_hash: ContentHash,
    /// Yanked versions are not picked for new resolutions, but can still be downloaded.
    #[serde(default)]
    pub yanked: bool,
}

/// A mod's page: its description and versions. Who may publish it is up to its scope: see
/// [`ScopeDetails`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModDetails {
    pub name: String,
    /// Description of the newest version that is not yanked.
    pub description: Option<String>,
    /// Newest first.
    pub versions: Vec<VersionDetails>,
}

/// One version in [`ModDetails`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionDetails {
    pub version: Version,
    /// Checksum of the archive.
    pub checksum: Checksum,
    /// Content hash of the mod's files.
    pub content_hash: ContentHash,
    /// Size of the archive, in bytes.
    pub size: u64,
    pub yanked: bool,
    pub published_at: Timestamp,
    /// Missing while the registry cannot look up accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_by: Option<User>,
}

/// What clients need to know of a registry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryInfo {
    /// Address of the server that keeps the accounts and scopes, where scopes are managed. `None` if
    /// that is the registry itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accounts_server: Option<String>,
}

/// A registry account, as shown publicly.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct User {
    /// Name of the account, unique within the registry.
    pub login: String,
}

/// Results of a search, one page at a time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResults {
    pub mods: Vec<SearchHit>,
    /// Number of matching mods across all pages.
    pub total: u64,
}

/// One mod in [`SearchResults`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub name: String,
    pub description: Option<String>,
    /// Newest version that is not yanked, or the newest if all are.
    pub newest_version: Version,
}

/// Query of a search.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    /// Text to look for in names, whatever its case and reading `-` as `_`. Lists every mod
    /// when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    /// Page to return, from 1. The registry chooses how many mods a page has; one past the
    /// last is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
}

/// Answer to a successful publish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    pub name: String,
    pub version: Version,
    /// Checksum of the archive, as received.
    pub checksum: Checksum,
    /// Content hash of the mod's files.
    pub content_hash: ContentHash,
}

/// A scope that mods are named in, and who is in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeDetails {
    /// Without its `@`.
    pub name: String,
    pub members: Vec<Member>,
}

/// An account in a scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub login: String,
    pub role: Role,
}

/// What a member of a scope may do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Publish and yank the mods of the scope.
    #[default]
    Member,
    /// That, and add and remove members.
    Admin,
}

/// Accounts to add to a scope, by login. Those who are in it already become admins if that is
/// the `role`, and keep theirs otherwise. Nothing changes if there is no account with one of the
/// logins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewMembers {
    pub logins: Vec<String>,
    #[serde(default)]
    pub role: Role,
}

/// Accounts to remove from a scope, by login. Nothing changes if there is no account with one of
/// them, or if the scope would be left without an admin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Members {
    pub logins: Vec<String>,
}

/// Query of the page where a person allows a program on their machine to have a token.
///
/// The page sends the browser to `http://127.0.0.1:<port>/`, with `state` and either a `code`, or an
/// `error` if the person does not allow it. Nothing is made until the code is exchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRequest {
    /// Where the program listens, on `127.0.0.1`.
    pub port: u16,
    /// Handed back, for the program to know that the answer is to its request.
    pub state: String,
    /// The PKCE challenge, always made with `S256`.
    pub code_challenge: String,
    /// What to call the token, such as the program and the machine. The person can change it.
    pub name: String,
    /// What the token is to allow, separated by spaces: `publish_new`, `publish_update` and `yank`, or
    /// `manage_scopes`, which needs a token of its own.
    pub permissions: String,
}

/// Exchanges the code that answers a [`TokenRequest`]. It works once, for about a minute.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenExchange {
    pub code: String,
    /// The PKCE verifier of the [`TokenRequest::code_challenge`].
    pub code_verifier: String,
}

/// A token just made.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewToken {
    pub token: String,
}

// The secrets stay out of logs.
impl fmt::Debug for TokenExchange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenExchange").finish_non_exhaustive()
    }
}

impl fmt::Debug for NewToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewToken").finish_non_exhaustive()
    }
}

/// Body of a successful change that has nothing else to report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Success {
    pub ok: bool,
}

impl Success {
    pub const fn new() -> Self {
        Self { ok: true }
    }
}

/// Body of every failed request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub code: ErrorCode,
    /// Explanation for people, which may change; act on `code` instead.
    pub message: String,
}

/// What went wrong, for clients to act on.
///
/// Codes unknown to a client (from a newer registry) deserialize as [`ErrorCode::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ErrorCode {
    /// The request is malformed.
    BadRequest,
    /// No valid API token was sent.
    Unauthorized,
    /// The token does not allow this, or its user is not in the scope or not an admin of it.
    Forbidden,
    /// The mod, version or scope does not exist.
    NotFound,
    /// The archive or its `rmod.toml` is invalid.
    InvalidPackage,
    /// The archive is larger than the registry accepts.
    TooLarge,
    /// This version is already published; versions are never replaced.
    VersionExists,
    /// The name is taken by another mod or too close to one, or, for a scope, taken or reserved.
    NameTaken,
    /// The registry cannot do this for now, such as because it cannot look up accounts. Retrying
    /// later helps.
    Unavailable,
    /// The registry failed; retrying may help.
    Internal,
    #[serde(other)]
    Other,
}

impl fmt::Display for ErrorBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ErrorBody {}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn index_wire_format() {
        let checksum = Checksum::of(b"physics");
        let content_hash = ContentHash::of_files([("rmod.toml", &b"physics"[..])]);
        let index = ModIndex {
            name: "@alice/physics".into(),
            versions: vec![
                IndexVersion {
                    version: Version::new(1, 0, 0),
                    dependencies: BTreeMap::new(),
                    compat: Compat::default(),
                    checksum,
                    content_hash,
                    yanked: true,
                },
                IndexVersion {
                    version: Version::new(1, 2, 0),
                    dependencies: [("@alice/math".to_owned(), VersionReq::parse("^0.3").unwrap())]
                        .into(),
                    compat: serde_json::from_value(json!({ "some": "0.3", "other": "1" })).unwrap(),
                    checksum,
                    content_hash,
                    yanked: false,
                },
            ],
        };
        let value = serde_json::to_value(&index).unwrap();
        assert_eq!(
            value,
            json!({
                "name": "@alice/physics",
                "versions": [
                    {
                        "version": "1.0.0",
                        "checksum": checksum.to_string(),
                        "content_hash": content_hash.to_string(),
                        "yanked": true,
                    },
                    {
                        "version": "1.2.0",
                        "dependencies": { "@alice/math": "^0.3" },
                        "compat": { "other": "^1", "some": "^0.3" },
                        "checksum": checksum.to_string(),
                        "content_hash": content_hash.to_string(),
                        "yanked": false,
                    },
                ],
            })
        );
        assert_eq!(serde_json::from_value::<ModIndex>(value).unwrap(), index);
    }

    #[test]
    fn members_are_added_as_members_by_default() {
        let new: NewMembers = serde_json::from_value(json!({ "logins": ["bob"] })).unwrap();
        assert_eq!(new.role, Role::Member);
        let admin = Member {
            login: "alice".into(),
            role: Role::Admin,
        };
        assert_eq!(
            serde_json::to_value(admin).unwrap(),
            json!({ "login": "alice", "role": "admin" })
        );
    }

    #[test]
    fn unknown_error_codes_are_other() {
        let body: ErrorBody =
            serde_json::from_value(json!({ "code": "rate_limited", "message": "slow down" }))
                .unwrap();
        assert_eq!(body.code, ErrorCode::Other);
        let body: ErrorBody =
            serde_json::from_value(json!({ "code": "version_exists", "message": "taken" }))
                .unwrap();
        assert_eq!(body.code, ErrorCode::VersionExists);
    }
}
