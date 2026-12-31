//! The lockfile: the exact mods a project was resolved to.
//!
//! Written next to the manifest, it records for every mod taken from a registry or
//! the store which version was picked, where it came from and the content hash of its files
//! (see [`ContentHash`]), which identifies it whatever archive carried it.
//! Resolving with the lockfile gives the same mods on every machine, and a mod bundled in an
//! rpak can be checked against it.
//!
//! ```toml
//! # Generated from the manifest of the project. Do not edit by hand.
//! version = 1
//!
//! [[mod]]
//! name = "@alice/physics"
//! version = "1.2.0"
//! source = "registry+https://mods.example.com"
//! content_hash = "6ee4d01132d13faddfa7c3348109faa9069c4e772ba5fd8b2f164b5627023517"
//! ```
//!
//! Mods are locked by their own names, not by the aliases the manifest gives them.
//! `path` dependencies are not locked: they are the project's own files.

use rmod::ContentHash;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// Format version written in the lockfile.
const FORMAT_VERSION: u32 = 1;

const HEADER: &str = "# Generated from the manifest of the project. Do not edit by hand.\n";

/// Contents of a lockfile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lockfile {
    /// Locked mods, sorted by name, at most one per name.
    mods: Vec<LockedMod>,
}

/// A mod pinned to one version and content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LockedMod {
    pub name: String,
    pub version: Version,
    pub source: Source,
    /// Content hash of the mod's files, as listed by its registry.
    pub content_hash: ContentHash,
}

/// Where a locked mod came from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    /// An rmod registry, by base URL (without a trailing `/`). Written `registry+<url>`.
    Registry(String),
    /// Added to the mod store by hand, such as a local build. Written
    /// `local`. It cannot be downloaded: other machines must add it the same way.
    Local,
}

impl Source {
    /// The registry at `url`, which is normalized by dropping trailing `/`.
    pub fn registry(url: &str) -> Self {
        Self::Registry(url.trim_end_matches('/').to_owned())
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Registry(url) => write!(f, "registry+{url}"),
            Self::Local => f.write_str("local"),
        }
    }
}

impl FromStr for Source {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == "local" {
            Ok(Self::Local)
        } else if let Some(url) = s.strip_prefix("registry+").filter(|url| !url.is_empty()) {
            Ok(Self::registry(url))
        } else {
            Err(format!(
                "unknown source `{s}`: expected `registry+<url>` or `local`"
            ))
        }
    }
}

impl Serialize for Source {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// The file as stored.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LockfileToml {
    version: u32,
    #[serde(rename = "mod", default)]
    mods: Vec<LockedMod>,
}

impl Lockfile {
    /// A lockfile with `mods`, which must have distinct names.
    pub fn new(mods: impl IntoIterator<Item = LockedMod>) -> Result<Self, LockError> {
        let mut mods: Vec<LockedMod> = mods.into_iter().collect();
        mods.sort_by(|a, b| a.name.cmp(&b.name));
        if let Some(pair) = mods.windows(2).find(|pair| pair[0].name == pair[1].name) {
            return Err(LockError::Invalid(format!(
                "mod `{}` is locked more than once",
                pair[0].name
            )));
        }
        if let Some(locked) = mods.iter().find(|m| !rmod::is_valid_name(&m.name)) {
            return Err(LockError::Invalid(format!(
                "`{}` is not a valid mod name",
                locked.name
            )));
        }
        Ok(Self { mods })
    }

    /// Locked mods, sorted by name.
    pub fn mods(&self) -> &[LockedMod] {
        &self.mods
    }

    /// The locked mod named `name`, if any.
    pub fn get(&self, name: &str) -> Option<&LockedMod> {
        self.mods
            .binary_search_by(|m| m.name.as_str().cmp(name))
            .ok()
            .map(|index| &self.mods[index])
    }

    /// Reads and parses the lockfile at `path`, `None` if there is none: not every project has one.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Option<Self>, LockError> {
        let path = path.as_ref();
        match std::fs::read_to_string(path) {
            Ok(contents) => contents.parse().map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(LockError::Io {
                path: path.to_path_buf(),
                source,
            }),
        }
    }

    /// Writes the lockfile at `path`.
    pub fn write(&self, path: impl AsRef<Path>) -> Result<(), LockError> {
        let path = path.as_ref();
        std::fs::write(path, self.to_string()).map_err(|source| LockError::Io {
            path: path.to_path_buf(),
            source,
        })
    }
}

impl fmt::Display for Lockfile {
    /// The file's contents, deterministic for the same mods.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = LockfileToml {
            version: FORMAT_VERSION,
            mods: self.mods.clone(),
        };
        let body = toml::to_string(&file).map_err(|_| fmt::Error)?;
        write!(f, "{HEADER}{body}")
    }
}

impl FromStr for Lockfile {
    type Err = LockError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let file: LockfileToml = toml::from_str(s).map_err(LockError::Parse)?;
        if file.version != FORMAT_VERSION {
            return Err(LockError::Invalid(format!(
                "format version {} is not supported (only version {FORMAT_VERSION} is)",
                file.version
            )));
        }
        Self::new(file.mods)
    }
}

/// Error returned when a lockfile cannot be read, parsed or written.
#[derive(Debug)]
pub enum LockError {
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    Parse(toml::de::Error),
    Invalid(String),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Parse(source) => write!(f, "failed to parse lockfile: {source}"),
            Self::Invalid(message) => write!(f, "invalid lockfile: {message}"),
        }
    }
}

impl std::error::Error for LockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse(source) => Some(source),
            Self::Invalid(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn locked(name: &str, version: &str, source: Source) -> LockedMod {
        LockedMod {
            name: name.into(),
            version: version.parse().unwrap(),
            source,
            content_hash: ContentHash::of_files([("rmod.toml", name.as_bytes())]),
        }
    }

    #[test]
    fn round_trips_sorted() {
        let lock = Lockfile::new([
            locked("ui", "0.3.1", Source::Local),
            locked(
                "@alice/physics",
                "1.2.0",
                Source::registry("https://mods.example.com/"),
            ),
        ])
        .unwrap();
        let text = lock.to_string();
        assert!(text.starts_with(HEADER), "{text}");
        assert!(text.contains("version = 1"), "{text}");
        assert!(
            text.contains("source = \"registry+https://mods.example.com\""),
            "{text}"
        );
        assert!(
            text.find("@alice/physics").unwrap() < text.find("ui").unwrap(),
            "{text}"
        );
        assert_eq!(text.parse::<Lockfile>().unwrap(), lock);
        assert_eq!(lock.get("ui").unwrap().source, Source::Local);
        assert_eq!(lock.get("other"), None);
    }

    #[test]
    fn rejects_invalid_lockfiles() {
        let dup = Lockfile::new([
            locked("ui", "1.0.0", Source::Local),
            locked("ui", "2.0.0", Source::Local),
        ]);
        assert!(matches!(dup, Err(LockError::Invalid(_))));

        let good = Lockfile::new([locked("ui", "1.0.0", Source::Local)])
            .unwrap()
            .to_string();
        for (from, to) in [
            ("version = 1", "version = 2"),
            ("source = \"local\"", "source = \"git+https://x\""),
            ("name = \"ui\"", "name = \"../ui\""),
        ] {
            let text = good.replace(from, to);
            assert!(text.parse::<Lockfile>().is_err(), "{text}");
        }
    }

    #[test]
    fn missing_lockfile_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("engine.lock");
        assert_eq!(Lockfile::from_path(&path).unwrap(), None);
        let lock = Lockfile::new([locked("ui", "1.0.0", Source::Local)]).unwrap();
        lock.write(&path).unwrap();
        assert_eq!(Lockfile::from_path(&path).unwrap(), Some(lock));
    }
}
