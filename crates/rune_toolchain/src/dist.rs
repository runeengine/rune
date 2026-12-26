//! The distribution server: where the index and archives are downloaded from.
//!
//! The index names archives without URLs, so where they are downloaded from is this front's
//! setting ([`Server`]): mirrors copy the files as they are, and nothing but the index's
//! signature has to be trusted.

use crate::{Archive, Error, Index, TrustedKeys};
use semver::Version;
use std::path::PathBuf;
use std::time::Duration;

/// Environment variable naming a mirror to use instead of the official server: a base URL
/// laid out as `<base>/runtime/index.json`, `<base>/runtime/index.json.sig` and
/// `<base>/runtime/<version>/<file>`. `file://` URLs are read from disk.
pub const DIST_SERVER_ENV: &str = "RUNE_DIST_SERVER";

/// Where the official index is served: GitHub Pages, behind the project's own domain, so that
/// the index can move without changing published fronts.
const OFFICIAL_INDEX: &str = "https://dist.runeengine.org/runtime";

/// Where official archives are served (GitHub Releases, one release per version).
const OFFICIAL_RELEASES: &str = "https://github.com/runeengine/rune/releases/download";

/// The largest index or signature read.
const MAX_INDEX_SIZE: u64 = 16 * 1024 * 1024;
const MAX_SIGNATURE_SIZE: u64 = 64 * 1024;

/// Where the index and archives are downloaded from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Server {
    /// The index on `dist.runeengine.org` and archives in GitHub Releases.
    Official,
    /// A mirror at this base URL (see [`DIST_SERVER_ENV`]).
    Mirror(String),
}

impl Server {
    /// The mirror [`DIST_SERVER_ENV`] names, or the official server.
    pub fn from_env() -> Self {
        match std::env::var(DIST_SERVER_ENV) {
            Ok(base) if !base.trim().is_empty() => Self::Mirror(base.trim().to_owned()),
            _ => Self::Official,
        }
    }

    fn index_base(&self) -> String {
        match self {
            Self::Official => OFFICIAL_INDEX.to_owned(),
            Self::Mirror(base) => format!("{}/runtime", base.trim_end_matches('/')),
        }
    }

    pub fn index_url(&self) -> String {
        format!("{}/index.json", self.index_base())
    }

    pub fn signature_url(&self) -> String {
        format!("{}/index.json.sig", self.index_base())
    }

    pub fn archive_url(&self, version: &Version, archive: &Archive) -> String {
        match self {
            Self::Official => format!("{OFFICIAL_RELEASES}/v{version}/{}", archive.file),
            Self::Mirror(_) => format!("{}/{version}/{}", self.index_base(), archive.file),
        }
    }
}

/// A distribution server, with the keys trusted to sign its index.
pub struct Dist {
    server: Server,
    keys: TrustedKeys,
    agent: ureq::Agent,
}

impl Dist {
    /// The server `server`, whose index must be signed by one of `keys` (minisign public
    /// keys, base64).
    pub fn new<S: AsRef<str>>(server: Server, keys: &[S]) -> Result<Self, Error> {
        let keys = TrustedKeys::new(keys)?;
        Ok(Self {
            server,
            keys,
            agent: agent(None),
        })
    }

    /// The same server, giving up on any request that takes longer than `timeout` as a
    /// whole: for looking for releases before running a project, which must not hold it up.
    /// Reading a `file://` mirror has no timeout.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.agent = agent(Some(timeout));
        self
    }

    /// The server [`DIST_SERVER_ENV`] names, trusting the keys a front trusts (see
    /// [`trusted_keys_from_env`](crate::trusted_keys_from_env)).
    pub fn from_env() -> Result<Self, Error> {
        Self::new(Server::from_env(), &crate::trusted_keys_from_env())
    }

    pub fn server(&self) -> &Server {
        &self.server
    }

    pub(crate) fn keys(&self) -> &TrustedKeys {
        &self.keys
    }

    /// Downloads the index, checks its signature against the trusted keys and reads it.
    pub fn index(&self) -> Result<Index, Error> {
        self.download_index().map(|(index, _, _)| index)
    }

    /// The index as [`index`](Self::index) reads it, with the bytes of the index and of its
    /// signature as downloaded.
    pub(crate) fn download_index(&self) -> Result<(Index, Vec<u8>, Vec<u8>), Error> {
        if self.keys.is_empty() {
            return Err(Error::NoTrustedKeys);
        }
        let url = self.server.index_url();
        let data = self.get(&url, MAX_INDEX_SIZE)?;
        let signature_url = self.server.signature_url();
        let signature = self.get(&signature_url, MAX_SIGNATURE_SIZE)?;
        let index = self.keys.verify(&data, &url, &signature, &signature_url)?;
        Ok((index, data, signature))
    }

    /// Downloads the archive of `version` and checks its size and SHA-256 against the index.
    pub fn download(&self, version: &Version, archive: &Archive) -> Result<Vec<u8>, Error> {
        let url = self.server.archive_url(version, archive);
        // One byte more than expected, to tell a larger archive from one of the right size.
        let data = self.get(&url, archive.size.saturating_add(1))?;
        archive.check(&data).map_err(|message| Error::Archive {
            file: archive.file.clone(),
            message,
        })?;
        Ok(data)
    }

    /// The body at `url`, at most `limit` bytes: over HTTP(S), or from disk for `file://`.
    fn get(&self, url: &str, limit: u64) -> Result<Vec<u8>, Error> {
        let failed = |message: String| Error::Download {
            url: url.to_owned(),
            message,
        };
        if let Some(path) = file_path(url) {
            let path = path.map_err(|()| failed("not a valid file URL".into()))?;
            let metadata = std::fs::metadata(&path).map_err(|e| failed(e.to_string()))?;
            if metadata.len() > limit {
                return Err(failed(format!("larger than {limit} bytes")));
            }
            return std::fs::read(&path).map_err(|e| failed(e.to_string()));
        }
        let mut response = self
            .agent
            .get(url)
            .call()
            .map_err(|e| failed(e.to_string()))?;
        response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| failed(e.to_string()))
    }
}

/// The HTTP agent: generous timeouts for connecting and for the response to start, or
/// `timeout` for each request as a whole.
fn agent(timeout: Option<Duration>) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .user_agent(concat!("rune_toolchain/", env!("CARGO_PKG_VERSION")));
    match timeout {
        Some(timeout) => config.timeout_global(Some(timeout)),
        None => config
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60))),
    }
    .build()
    .into()
}

/// The path a `file://` URL names, or `None` for other URLs.
fn file_path(url: &str) -> Option<Result<PathBuf, ()>> {
    if !url.starts_with("file:") {
        return None;
    }
    Some(
        url::Url::parse(url)
            .map_err(|_| ())
            .and_then(|url| url.to_file_path()),
    )
}
