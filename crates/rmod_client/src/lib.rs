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
//! if let Some(index) = client.index("physics")? {
//!     let newest = index.versions.last().unwrap();
//!     let archive = client.download("physics", &newest.version, &newest.checksum)?;
//! }
//! # Ok::<(), rmod_client::Error>(())
//! ```

use rmod::Checksum;
use rmod_api::{
    ErrorBody, ErrorCode, ModDetails, ModIndex, Owners, OwnersChange, Published, SearchQuery,
    SearchResults, Success, User, paths,
};
use semver::Version;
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

    /// The owners of `name`, or `None` if the registry has no such mod.
    pub fn owners(&self, name: &str) -> Result<Option<Owners>, Error> {
        check_name(name)?;
        not_found_as_none(self.get_json(&paths::owners(name)))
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

    /// Makes the accounts with `logins` owners of `name`, besides those it has. Needs a token.
    pub fn add_owners(&self, name: &str, logins: &[&str]) -> Result<(), Error> {
        check_name(name)?;
        let url = self.url(&paths::owners(name));
        self.change_owners(self.agent.put(&url), &url, logins)
    }

    /// Removes the accounts with `logins` from the owners of `name`, ignoring those that are
    /// not. The registry refuses to remove the last owners. Needs a token.
    pub fn remove_owners(&self, name: &str, logins: &[&str]) -> Result<(), Error> {
        check_name(name)?;
        let url = self.url(&paths::owners(name));
        self.change_owners(self.agent.delete(&url).force_send_body(), &url, logins)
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

    fn change_owners(
        &self,
        request: ureq::RequestBuilder<ureq::typestate::WithBody>,
        url: &str,
        logins: &[&str],
    ) -> Result<(), Error> {
        let change = OwnersChange {
            logins: logins.iter().map(|&login| login.to_owned()).collect(),
        };
        let body = serde_json::to_vec(&change).expect("a list of strings serializes");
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
    /// A mod name that cannot exist, refused before making a request.
    InvalidName(String),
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
            Self::InvalidName(name) => write!(f, "`{name}` is not a valid mod name"),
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
    if rmod::is_valid_name(name) {
        Ok(())
    } else {
        Err(Error::InvalidName(name.to_owned()))
    }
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
