//! The last index a front downloaded and checked, kept so that it downloads it at most once
//! in a while, and still knows what was released when it is offline.
//!
//! ```text
//! <toolchains>/index/
//! ├── index.json       as downloaded
//! ├── index.json.sig   its signature, checked again whenever it is read
//! └── state.toml       where it came from and when
//! ```

use crate::store::write_atomic;
use crate::{Dist, Error, Index, Toolchains};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Directory of the cached index inside the toolchains directory. Not a version, so never
/// taken for a toolchain.
const CACHE_DIR: &str = "index";
const INDEX_FILE: &str = "index.json";
const SIGNATURE_FILE: &str = "index.json.sig";
const STATE_FILE: &str = "state.toml";

/// `state.toml`.
#[derive(Serialize, Deserialize)]
struct State {
    /// The URL the index was downloaded from: a cache from another server is not used.
    index_url: String,
    /// When it was downloaded, in seconds since the Unix epoch.
    fetched: u64,
}

/// An index, and how it was obtained (see [`Dist::index_cached`]).
#[derive(Debug)]
pub struct CachedIndex {
    pub index: Index,
    pub source: IndexSource,
}

/// How [`Dist::index_cached`] obtained an index.
#[derive(Debug)]
pub enum IndexSource {
    /// Downloaded now, and cached.
    Downloaded,
    /// The cached copy, recent enough not to download it again.
    Cached,
    /// The cached copy, older than asked for: downloading failed with this error.
    Stale(Error),
}

impl Toolchains {
    fn index_cache_dir(&self) -> PathBuf {
        self.root().join(CACHE_DIR)
    }
}

impl Dist {
    /// The index cached under `toolchains` by [`index_cached`](Self::index_cached), whatever
    /// its age, without downloading anything: `None` when there is none from this server
    /// that a trusted key signed.
    pub fn cached_index(&self, toolchains: &Toolchains) -> Option<Index> {
        self.read_cache(&toolchains.index_cache_dir())
            .map(|(index, _)| index)
    }

    /// The index, downloaded at most once every `max_age`: the copy cached under
    /// `toolchains` is used while it is younger than that, and when downloading fails.
    /// `Duration::ZERO` always downloads.
    ///
    /// A cached copy is used only if it came from this server and is still signed by a key
    /// this front trusts. A cache that cannot be written is not an error: the index is still
    /// returned.
    pub fn index_cached(
        &self,
        toolchains: &Toolchains,
        max_age: Duration,
    ) -> Result<CachedIndex, Error> {
        let dir = toolchains.index_cache_dir();
        let cached = self.read_cache(&dir);
        if let Some((index, fetched)) = &cached
            && age(*fetched).is_some_and(|age| age < max_age)
        {
            return Ok(CachedIndex {
                index: index.clone(),
                source: IndexSource::Cached,
            });
        }
        match self.download_index() {
            Ok((index, data, signature)) => {
                // Only a cache: failing to write it costs a download next time.
                let _ = self.write_cache(&dir, &data, &signature);
                Ok(CachedIndex {
                    index,
                    source: IndexSource::Downloaded,
                })
            }
            Err(error) => match cached {
                Some((index, _)) => Ok(CachedIndex {
                    index,
                    source: IndexSource::Stale(error),
                }),
                None => Err(error),
            },
        }
    }

    /// The cached index and when it was downloaded, if there is a usable one.
    fn read_cache(&self, dir: &Path) -> Option<(Index, u64)> {
        let state: State =
            toml::from_str(&std::fs::read_to_string(dir.join(STATE_FILE)).ok()?).ok()?;
        if state.index_url != self.server().index_url() {
            return None;
        }
        let index_path = dir.join(INDEX_FILE);
        let signature_path = dir.join(SIGNATURE_FILE);
        let data = std::fs::read(&index_path).ok()?;
        let signature = std::fs::read(&signature_path).ok()?;
        let index = self
            .keys()
            .verify(
                &data,
                &index_path.display().to_string(),
                &signature,
                &signature_path.display().to_string(),
            )
            .ok()?;
        Some((index, state.fetched))
    }

    fn write_cache(&self, dir: &Path, data: &[u8], signature: &[u8]) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let state = State {
            index_url: self.server().index_url(),
            fetched: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
        };
        // The state is written last: until then, an older state names an index that no
        // longer verifies, or a different server, and the cache is not used.
        let _ = std::fs::remove_file(dir.join(STATE_FILE));
        write_atomic(&dir.join(INDEX_FILE), data)?;
        write_atomic(&dir.join(SIGNATURE_FILE), signature)?;
        write_atomic(
            &dir.join(STATE_FILE),
            toml::to_string(&state)
                .expect("the state serializes")
                .as_bytes(),
        )
    }
}

/// How long ago `fetched` (seconds since the Unix epoch) was. `None` for a time in the
/// future, as after the clock was set back: such a cache counts as old.
fn age(fetched: u64) -> Option<Duration> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH + Duration::from_secs(fetched))
        .ok()
}
