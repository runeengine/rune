//! Paths of the API, relative to the registry's base URL.
//!
//! The functions build request paths for clients; the `*_ROUTE` constants are the same
//! paths as route patterns (`{name}` captures), for servers.

use semver::Version;

/// Prefix of the API proper; the index is outside it.
pub const API_PREFIX: &str = "/api/v1";

/// Header carrying the API token, as `Bearer <token>`.
pub const AUTHORIZATION_HEADER: &str = "authorization";

pub const INDEX_ROUTE: &str = "/index/{name}";
pub const MODS_ROUTE: &str = "/api/v1/mods";
pub const MOD_ROUTE: &str = "/api/v1/mods/{name}";
pub const DOWNLOAD_ROUTE: &str = "/api/v1/mods/{name}/{version}/download";
pub const YANK_ROUTE: &str = "/api/v1/mods/{name}/{version}/yank";
pub const UNYANK_ROUTE: &str = "/api/v1/mods/{name}/{version}/unyank";
pub const OWNERS_ROUTE: &str = "/api/v1/mods/{name}/owners";
pub const ME_ROUTE: &str = "/api/v1/me";

// Mod names are restricted to `[a-z0-9_-]` (see `rmod::is_valid_name`) and versions to
// semver, so neither needs percent-encoding.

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

pub fn owners(name: &str) -> String {
    format!("{MODS_ROUTE}/{name}/owners")
}

/// The [`User`](crate::User) the request's token belongs to.
pub fn me() -> String {
    ME_ROUTE.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fills a route pattern's captures, as a server would match them.
    fn fill(route: &str, name: &str, version: &str) -> String {
        route.replace("{name}", name).replace("{version}", version)
    }

    #[test]
    fn paths_match_routes() {
        let v = Version::new(1, 2, 3);
        assert_eq!(index("ui"), fill(INDEX_ROUTE, "ui", ""));
        assert_eq!(mod_details("ui"), fill(MOD_ROUTE, "ui", ""));
        assert_eq!(download("ui", &v), fill(DOWNLOAD_ROUTE, "ui", "1.2.3"));
        assert_eq!(yank("ui", &v), fill(YANK_ROUTE, "ui", "1.2.3"));
        assert_eq!(unyank("ui", &v), fill(UNYANK_ROUTE, "ui", "1.2.3"));
        assert_eq!(owners("ui"), fill(OWNERS_ROUTE, "ui", ""));
        assert!(MODS_ROUTE.starts_with(API_PREFIX));
    }
}
