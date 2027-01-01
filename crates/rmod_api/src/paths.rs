//! Paths of the API, relative to the registry's base URL.
//!
//! The functions build request paths for clients; the `*_ROUTE` constants are the same
//! paths as route patterns (`{name}` captures), for servers.
//!
//! The name of a mod takes two segments, its scope with the `@` and the rest: `{scope}` and
//! `{name}` in [`MOD_ROUTE`] and the like. Scopes on their own, in [`SCOPE_ROUTE`], are written
//! without the `@`.

use semver::Version;

/// Prefix of the API proper; the index is outside it.
pub const API_PREFIX: &str = "/api/v1";

/// Header carrying the API token, as `Bearer <token>`.
pub const AUTHORIZATION_HEADER: &str = "authorization";

pub const INDEX_ROUTE: &str = "/index/{scope}/{name}";
pub const MODS_ROUTE: &str = "/api/v1/mods";
pub const MOD_ROUTE: &str = "/api/v1/mods/{scope}/{name}";
pub const DOWNLOAD_ROUTE: &str = "/api/v1/mods/{scope}/{name}/{version}/download";
pub const YANK_ROUTE: &str = "/api/v1/mods/{scope}/{name}/{version}/yank";
pub const UNYANK_ROUTE: &str = "/api/v1/mods/{scope}/{name}/{version}/unyank";
pub const SCOPE_ROUTE: &str = "/api/v1/scopes/{scope}";
pub const SCOPE_MEMBERS_ROUTE: &str = "/api/v1/scopes/{scope}/members";
pub const INFO_ROUTE: &str = "/api/v1/info";
pub const ME_ROUTE: &str = "/api/v1/me";
pub const TOKENS_ROUTE: &str = "/api/v1/tokens";
/// A page for browsers, not part of the API proper.
pub const TOKEN_REQUEST_ROUTE: &str = "/account/tokens/request";

// Mod names are restricted to `[a-z0-9_-]`, with an `@` before the scope and a `/` after it (see
// `rmod::is_valid_name`), and versions to semver, so neither needs percent-encoding.

/// [`ModIndex`](crate::ModIndex) of `name`.
pub fn index(name: &str) -> String {
    format!("/index/{name}")
}

/// Search ([`SearchQuery`](crate::SearchQuery) as query string) and publish.
pub fn mods() -> String {
    MODS_ROUTE.to_owned()
}

/// [`ModDetails`](crate::ModDetails) of `name`.
pub fn mod_details(name: &str) -> String {
    format!("{MODS_ROUTE}/{name}")
}

/// Archive of `name` at `version`.
pub fn download(name: &str, version: &Version) -> String {
    format!("{MODS_ROUTE}/{name}/{version}/download")
}

pub fn yank(name: &str, version: &Version) -> String {
    format!("{MODS_ROUTE}/{name}/{version}/yank")
}

pub fn unyank(name: &str, version: &Version) -> String {
    format!("{MODS_ROUTE}/{name}/{version}/unyank")
}

/// The scope `scope`, without its `@`: [`ScopeDetails`](crate::ScopeDetails), and creating it.
pub fn scope(scope: &str) -> String {
    format!("{API_PREFIX}/scopes/{scope}")
}

/// Adding ([`NewMembers`](crate::NewMembers)) and removing ([`Members`](crate::Members)) members
/// of `scope`, without its `@`.
pub fn scope_members(scope: &str) -> String {
    format!("{API_PREFIX}/scopes/{scope}/members")
}

/// The [`RegistryInfo`](crate::RegistryInfo).
pub fn info() -> String {
    INFO_ROUTE.to_owned()
}

/// The [`User`](crate::User) the request's token belongs to.
pub fn me() -> String {
    ME_ROUTE.to_owned()
}

/// Exchanging a code for a token: [`TokenExchange`](crate::TokenExchange).
pub fn tokens() -> String {
    TOKENS_ROUTE.to_owned()
}

/// The page to open in a browser with a [`TokenRequest`](crate::TokenRequest) as its query.
pub fn token_request() -> String {
    TOKEN_REQUEST_ROUTE.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fills a route pattern's captures, as a server would match them.
    fn fill(route: &str) -> String {
        route
            .replace("{scope}/{name}", "@alice/ui")
            .replace("{scope}", "alice")
            .replace("{version}", "1.2.3")
    }

    #[test]
    fn paths_match_routes() {
        let (ui, v) = ("@alice/ui", Version::new(1, 2, 3));
        assert_eq!(index(ui), fill(INDEX_ROUTE));
        assert_eq!(mod_details(ui), fill(MOD_ROUTE));
        assert_eq!(download(ui, &v), fill(DOWNLOAD_ROUTE));
        assert_eq!(yank(ui, &v), fill(YANK_ROUTE));
        assert_eq!(unyank(ui, &v), fill(UNYANK_ROUTE));
        assert_eq!(scope("alice"), fill(SCOPE_ROUTE));
        assert_eq!(scope_members("alice"), fill(SCOPE_MEMBERS_ROUTE));
        assert_eq!(info(), INFO_ROUTE);
        assert!(MODS_ROUTE.starts_with(API_PREFIX));
    }
}
