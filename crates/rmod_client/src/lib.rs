//! Client for the rmod registry API, used by scribe to query and download rmods and by
//! tools to publish them.
//!
//! [`Client`] is blocking: scribe and the command line tools are not async, and a request
//! at a time is all they need.
//!
//! ```no_run
//! use rmod_client::Client;
//!
//! let client = Client::new("https://mods.example.com");
//! if let Some(index) = client.index("@alice/physics")? {
//!     let newest = index.versions.last().unwrap();
//!     let archive = client.download("@alice/physics", &newest.version, &newest.checksum)?;
//! }
//! # Ok::<(), rmod_client::Error>(())
//! ```

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rmod::Checksum;
use rmod_api::{
    ErrorBody, ErrorCode, Members, ModDetails, ModIndex, NewMembers, NewToken, Published,
    RegistryInfo, Role, ScopeDetails, SearchQuery, SearchResults, Success, TokenExchange,
    TokenRequest, User, paths,
};
use semver::Version;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt;
use std::time::Duration;

/// Largest JSON response read, in bytes.
const MAX_JSON_SIZE: u64 = 16 * 1024 * 1024;

/// Largest archive downloaded, in bytes.
const MAX_ARCHIVE_SIZE: u64 = 256 * 1024 * 1024;

/// A connection to one registry.
#[derive(Debug, Clone)]
pub struct Client {
    base_url: String,
    token: Option<String>,
    agent: ureq::Agent,
}

impl Client {
    /// A client for the registry at `base_url`, such as `https://mods.example.com`.
    pub fn new(base_url: impl Into<String>) -> Self {
        let config = ureq::Agent::config_builder()
            // Error answers carry an `ErrorBody`, read below.
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(300)))
            .user_agent(concat!("rmod_client/", env!("CARGO_PKG_VERSION")))
            .build();
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            token: None,
            agent: config.into(),
        }
    }

    /// Sends `token` with requests that change the registry.
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Every version of `name`, or `None` if the registry has no such mod.
    pub fn index(&self, name: &str) -> Result<Option<ModIndex>, Error> {
        check_name(name)?;
        not_found_as_none(self.get_json(&paths::index(name)))
    }

    /// The page of `name`, or `None` if the registry has no such mod.
    pub fn details(&self, name: &str) -> Result<Option<ModDetails>, Error> {
        check_name(name)?;
        not_found_as_none(self.get_json(&paths::mod_details(name)))
    }

    /// One page of the mods `query` matches.
    pub fn search(&self, query: &SearchQuery) -> Result<SearchResults, Error> {
        let url = self.url(&paths::mods());
        let mut request = self.agent.get(&url);
        if let Some(q) = &query.q {
            request = request.query("q", q);
        }
        if let Some(page) = query.page {
            request = request.query("page", page.to_string());
        }
        let response = request.call().map_err(transport(&url))?;
        parse_json(read_body(response, MAX_JSON_SIZE, &url)?, &url)
    }

    /// The scope `scope`, without its `@`, or `None` if the registry has no such scope.
    pub fn scope(&self, scope: &str) -> Result<Option<ScopeDetails>, Error> {
        check_scope(scope)?;
        not_found_as_none(self.get_json(&paths::scope(scope)))
    }

    /// Downloads the archive of `name` at `version` and checks that it has `checksum`, as
    /// listed in the index.
    pub fn download(
        &self,
        name: &str,
        version: &Version,
        checksum: &Checksum,
    ) -> Result<Vec<u8>, Error> {
        check_name(name)?;
        let url = self.url(&paths::download(name, version));
        let response = self.agent.get(&url).call().map_err(transport(&url))?;
        let archive = read_body(response, MAX_ARCHIVE_SIZE, &url)?;
        let actual = Checksum::of(&archive);
        if actual != *checksum {
            return Err(Error::ChecksumMismatch {
                url,
                expected: *checksum,
                actual,
            });
        }
        Ok(archive)
    }

    /// Publishes an archive. Needs a token.
    pub fn publish(&self, archive: &[u8]) -> Result<Published, Error> {
        let url = self.url(&paths::mods());
        let request = self
            .authorized(self.agent.put(&url))?
            .header("content-type", "application/octet-stream");
        let response = request.send(archive).map_err(transport(&url))?;
        parse_json(read_body(response, MAX_JSON_SIZE, &url)?, &url)
    }

    /// Yanks `name` at `version`, so that it is not picked for new resolutions. Needs a token.
    pub fn yank(&self, name: &str, version: &Version) -> Result<(), Error> {
        check_name(name)?;
        self.put_empty(&paths::yank(name, version))
    }

    /// Undoes [`Client::yank`]. Needs a token.
    pub fn unyank(&self, name: &str, version: &Version) -> Result<(), Error> {
        check_name(name)?;
        self.put_empty(&paths::unyank(name, version))
    }

    /// What to know of the registry.
    pub fn info(&self) -> Result<RegistryInfo, Error> {
        self.get_json(&paths::info())
    }

    /// Address of the server that keeps the accounts and scopes of the registry, which may be the
    /// registry itself. Scopes are changed with a client for it, and a token made there.
    pub fn accounts_url(&self) -> Result<String, Error> {
        let Some(server) = self.info()?.accounts_server else {
            return Ok(self.base_url.clone());
        };
        // A token is to be sent there: no less safely than to the registry.
        let safe = server.starts_with("https://")
            || (server.starts_with("http://") && self.base_url.starts_with("http://"));
        if safe && !server.contains(|c: char| c.is_control() || c.is_whitespace()) {
            Ok(server.trim_end_matches('/').to_owned())
        } else {
            Err(Error::InvalidResponse {
                url: self.url(&paths::info()),
                message: format!("{server:?} is not the address of an accounts server"),
            })
        }
    }

    /// Creates the scope `scope`, without its `@`, with the token's account as its admin. Needs a
    /// token to manage scopes, at the [server that keeps them](Self::accounts_url).
    pub fn create_scope(&self, scope: &str) -> Result<(), Error> {
        check_scope(scope)?;
        self.put_empty(&paths::scope(scope))
    }

    /// Adds the accounts with `logins` to `scope`, without its `@`. Those who are in it already
    /// become admins if that is the `role`, and keep theirs otherwise. Needs a token like
    /// [`create_scope`](Self::create_scope).
    pub fn add_members(&self, scope: &str, logins: &[&str], role: Role) -> Result<(), Error> {
        check_scope(scope)?;
        let url = self.url(&paths::scope_members(scope));
        let new = NewMembers {
            logins: owned(logins),
            role,
        };
        self.send_json(self.agent.put(&url), &url, &new)
    }

    /// Removes the accounts with `logins` from `scope`, without its `@`, ignoring those who are
    /// not in it. The last admin is not removed. Needs a token like
    /// [`create_scope`](Self::create_scope).
    pub fn remove_members(&self, scope: &str, logins: &[&str]) -> Result<(), Error> {
        check_scope(scope)?;
        let url = self.url(&paths::scope_members(scope));
        let members = Members {
            logins: owned(logins),
        };
        self.send_json(self.agent.delete(&url).force_send_body(), &url, &members)
    }

    /// The account the client's token belongs to: a check that the token works. Needs a
    /// token.
    pub fn me(&self) -> Result<User, Error> {
        let url = self.url(&paths::me());
        let response = self
            .authorized(self.agent.get(&url))?
            .call()
            .map_err(transport(&url))?;
        parse_json(read_body(response, MAX_JSON_SIZE, &url)?, &url)
    }

    /// The page where a person allows `request`, to open in a browser. Its answer has a code for
    /// [`exchange_token`](Self::exchange_token).
    pub fn token_request_url(&self, request: &TokenRequest) -> String {
        let port = request.port.to_string();
        let query = [
            ("port", port.as_str()),
            ("state", &request.state),
            ("code_challenge", &request.code_challenge),
            ("name", &request.name),
            ("permissions", &request.permissions),
        ]
        .map(|(name, value)| format!("{name}={}", utf8_percent_encode(value, NON_ALPHANUMERIC)));
        let page = self.url(&paths::token_request());
        format!("{page}?{}", query.join("&"))
    }

    /// The token that a person allowed, for the code that came with it.
    pub fn exchange_token(&self, exchange: &TokenExchange) -> Result<String, Error> {
        let url = self.url(&paths::tokens());
        let body = serde_json::to_vec(exchange).expect("the types of the API serialize");
        let request = self.agent.post(&url);
        let response = request
            .header("content-type", "application/json")
            .send(&body)
            .map_err(transport(&url))?;
        let new: NewToken = parse_json(read_body(response, MAX_JSON_SIZE, &url)?, &url)?;
        Ok(new.token)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    fn authorized<B>(
        &self,
        request: ureq::RequestBuilder<B>,
    ) -> Result<ureq::RequestBuilder<B>, Error> {
        let token = self.token.as_deref().ok_or(Error::NoToken)?;
        Ok(request.header("authorization", format!("Bearer {token}")))
    }

    fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        let url = self.url(path);
        let response = self.agent.get(&url).call().map_err(transport(&url))?;
        parse_json(read_body(response, MAX_JSON_SIZE, &url)?, &url)
    }

    fn send_json(
        &self,
        request: ureq::RequestBuilder<ureq::typestate::WithBody>,
        url: &str,
        body: &impl Serialize,
    ) -> Result<(), Error> {
        let body = serde_json::to_vec(body).expect("the types of the API serialize");
        let response = self
            .authorized(request)?
            .header("content-type", "application/json")
            .send(&body)
            .map_err(transport(url))?;
        let _: Success = parse_json(read_body(response, MAX_JSON_SIZE, url)?, url)?;
        Ok(())
    }

    fn put_empty(&self, path: &str) -> Result<(), Error> {
        let url = self.url(path);
        let response = self
            .authorized(self.agent.put(&url))?
            .send_empty()
            .map_err(transport(&url))?;
        let _: Success = parse_json(read_body(response, MAX_JSON_SIZE, &url)?, &url)?;
        Ok(())
    }
}

/// Error returned by a [`Client`].
#[derive(Debug)]
pub enum Error {
    /// The registry answered with an error.
    Api {
        url: String,
        status: u16,
        body: ErrorBody,
    },
    /// The registry could not be reached, or the connection failed.
    Transport { url: String, source: ureq::Error },
    /// The registry answered something that is not what the API describes.
    InvalidResponse { url: String, message: String },
    /// A downloaded archive does not have the checksum the index lists.
    ChecksumMismatch {
        url: String,
        expected: Checksum,
        actual: Checksum,
    },
    /// The request needs a token, and the client has none.
    NoToken,
    /// The name of a mod that a registry cannot have, refused before making a request. Those in
    /// registries are in a scope.
    InvalidName(String),
    /// A scope that cannot exist, refused before making a request.
    InvalidScope(String),
}

impl Error {
    /// The API error code, if the registry answered with an error.
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Self::Api { body, .. } => Some(body.code),
            _ => None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Api { url, status, body } => write!(f, "{url}: {} ({status})", body.message),
            Self::Transport { url, source } => write!(f, "{url}: {source}"),
            Self::InvalidResponse { url, message } => {
                write!(f, "{url}: unexpected response: {message}")
            }
            Self::ChecksumMismatch {
                url,
                expected,
                actual,
            } => write!(
                f,
                "{url}: the archive's checksum is {actual}, but the index lists {expected}"
            ),
            Self::NoToken => f.write_str("this needs an API token"),
            Self::InvalidName(name) => write!(
                f,
                "`{name}` cannot name a mod in a registry; those are in a scope, as in \
                 `@alice/physics`"
            ),
            Self::InvalidScope(scope) => write!(
                f,
                "`{scope}` cannot be a scope: scopes have 1 to 39 lowercase letters, digits and \
                 single `-`"
            ),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Transport { source, .. } => Some(source),
            Self::Api { body, .. } => Some(body),
            _ => None,
        }
    }
}

fn check_name(name: &str) -> Result<(), Error> {
    if rmod::is_valid_name(name) && rmod::split_scope(name).0.is_some() {
        Ok(())
    } else {
        Err(Error::InvalidName(name.to_owned()))
    }
}

fn check_scope(scope: &str) -> Result<(), Error> {
    if rmod::is_valid_scope(scope) {
        Ok(())
    } else {
        Err(Error::InvalidScope(scope.to_owned()))
    }
}

fn owned(logins: &[&str]) -> Vec<String> {
    logins.iter().map(|&login| login.to_owned()).collect()
}

fn transport(url: &str) -> impl FnOnce(ureq::Error) -> Error + '_ {
    move |source| Error::Transport {
        url: url.to_owned(),
        source,
    }
}

/// The body of a successful response, or the error the registry answered.
fn read_body(
    mut response: ureq::http::Response<ureq::Body>,
    limit: u64,
    url: &str,
) -> Result<Vec<u8>, Error> {
    let status = response.status();
    let body = response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(transport(url))?;
    if status.is_success() {
        return Ok(body);
    }
    let body = serde_json::from_slice(&body).unwrap_or_else(|_| ErrorBody {
        // Not from the registry API, such as a proxy's error page.
        code: ErrorCode::Other,
        message: status
            .canonical_reason()
            .unwrap_or("request failed")
            .to_owned(),
    });
    Err(Error::Api {
        url: url.to_owned(),
        status: status.as_u16(),
        body,
    })
}

fn parse_json<T: DeserializeOwned>(body: Vec<u8>, url: &str) -> Result<T, Error> {
    serde_json::from_slice(&body).map_err(|e| Error::InvalidResponse {
        url: url.to_owned(),
        message: e.to_string(),
    })
}

fn not_found_as_none<T>(result: Result<T, Error>) -> Result<Option<T>, Error> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.code() == Some(ErrorCode::NotFound) => Ok(None),
        Err(e) => Err(e),
    }
}
