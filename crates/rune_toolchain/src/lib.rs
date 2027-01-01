//! Versions of the Rune runtime installed side by side, and picking the one a project needs.
//!
//! The `rune` command is a front that updates itself, while each project, and each rpak,
//! needs the runtime of the Rune version it was made for. Runtimes are therefore kept apart,
//! one directory per version, and started as separate processes. See
//! `docs/design/toolchains.md` for the whole design.
//!
//! ```text
//! <toolchains>/            such as ~/.rune/toolchains
//! └── <version>/           named exactly after the version, such as 0.3.2
//!     ├── toolchain.toml   what the front needs to know without starting the runtime
//!     └── ...              the runtime's executable and its files
//! ```
//!
//! `toolchain.toml`:
//!
//! ```toml
//! version = "0.3.2"
//! contracts = [1]                 # versions of the front to runtime contract it speaks
//! executable = "rune-rt"          # relative to the toolchain directory
//! features = ["render", "window"] # what mods can require of it
//! ```
//!
//! Local builds of the runtime can be linked by name instead of installed (see
//! [`Toolchains::link`]), kept in `<toolchains>/links/<name>.toml`. The projects run are
//! remembered in `<toolchains>/projects.toml` (see [`Toolchains::remember_project`]), so
//! that toolchains none of them would pick can be removed (see [`Toolchains::unused`]).
//!
//! This crate reads, lists, links and picks toolchains, and defines how the front starts a
//! runtime (see [`Launch`]), for both sides. With the `index` feature, it reads, checks and
//! selects from the signed index of a distribution server (see [`Index`]), without network;
//! with `install`, it also downloads and installs toolchains from one (see [`Dist`] and
//! [`Toolchains::install`]), and caches its index under `<toolchains>/index/` (see
//! [`Dist::index_cached`]).

#[cfg(feature = "install")]
mod dist;
#[cfg(feature = "index")]
mod index;
#[cfg(feature = "install")]
mod index_cache;
#[cfg(feature = "install")]
mod install;
mod launch;
mod links;
mod metadata;
mod mods;
mod projects;
mod select;
mod store;

pub use launch::{CONTRACT_ARG, EXIT_FAILURE, EXIT_USAGE, Launch, LaunchError, MODS_ARG};
pub use links::{Link, RUNTIME_NAME, is_valid_link_name};
pub use metadata::{
    METADATA_ARG, METADATA_FILE_NAME, RUNTIME_FEATURES, SUPPORTED_CONTRACTS, Toolchain,
    runtime_metadata,
};
pub use mods::{LaunchMod, ModList, is_valid_mod_id};
pub use projects::{KnownProject, PROJECTS_FILE_NAME};
pub use select::{Override, Reason, Request, Selection};
pub use store::{Toolchains, write_atomic};

#[cfg(feature = "install")]
pub use dist::{DIST_SERVER_ENV, Dist, Server};
#[cfg(feature = "index")]
pub use index::{
    ARCHIVE_SIGNATURE_EXTENSION, Archive, INDEX_FORMAT, Index, IndexVersion, OFFICIAL_KEYS,
    SignedArchive, TARGET, TRUSTED_KEYS_ENV, TrustedKeys, archive_signature_comment,
    trusted_keys_from_env,
};
#[cfg(feature = "install")]
pub use index_cache::{CachedIndex, IndexSource};
#[cfg(feature = "install")]
pub use install::Installation;

use std::fmt;
use std::path::PathBuf;

/// Error returned when toolchains cannot be read or changed.
#[derive(Debug)]
pub enum Error {
    /// A file or directory could not be read or changed.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// A `toolchain.toml` is not valid TOML or does not match the expected structure.
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    /// A `toolchain.toml` parsed but does not fit the toolchain it describes.
    Invalid { path: PathBuf, message: String },
    /// A linked runtime could not be found or did not describe itself.
    Runtime { path: PathBuf, message: String },
    /// The name cannot name a link (see [`is_valid_link_name`]).
    InvalidLinkName(String),
    /// No link has this name.
    UnknownLink(String),
    /// A toolchain override is neither a version requirement nor a link name.
    InvalidOverride(String),
    /// Something could not be downloaded.
    Download { url: String, message: String },
    /// The index's signature is missing, malformed or not made by a trusted key.
    Signature { url: String, message: String },
    /// The index could not be read.
    Index { url: String, message: String },
    /// An archive does not match the index or cannot be unpacked.
    Archive { file: String, message: String },
    /// No key is trusted to sign the index or archives.
    NoTrustedKeys,
    /// A public key could not be read.
    InvalidKey(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "failed to access {}: {source}", path.display()),
            Self::Parse { path, source } => {
                write!(f, "failed to parse {}: {source}", path.display())
            }
            Self::Invalid { path, message } => write!(f, "invalid {}: {message}", path.display()),
            Self::Runtime { path, message } => write!(f, "{}: {message}", path.display()),
            Self::InvalidLinkName(name) => write!(
                f,
                "`{name}` cannot name a link: use a lowercase letter, then lowercase letters, \
                 digits, `_` and `-`, and not a version"
            ),
            Self::UnknownLink(name) => write!(f, "no toolchain is linked as `{name}`"),
            Self::InvalidOverride(text) => write!(
                f,
                "`{text}` is neither a version requirement nor the name of a linked toolchain"
            ),
            Self::Download { url, message } => write!(f, "failed to download {url}: {message}"),
            Self::Signature { url, message } => write!(f, "bad signature {url}: {message}"),
            Self::Index { url, message } => write!(f, "invalid index {url}: {message}"),
            Self::Archive { file, message } => write!(f, "invalid archive {file}: {message}"),
            Self::NoTrustedKeys => f.write_str(
                "no key is trusted to sign runtime releases; add one with \
                 RUNE_DIST_TRUSTED_KEYS",
            ),
            Self::InvalidKey(message) => write!(f, "invalid public key {message}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse { source, .. } => Some(source),
            Self::Invalid { .. }
            | Self::Runtime { .. }
            | Self::InvalidLinkName(_)
            | Self::UnknownLink(_)
            | Self::InvalidOverride(_)
            | Self::Download { .. }
            | Self::Signature { .. }
            | Self::Index { .. }
            | Self::Archive { .. }
            | Self::NoTrustedKeys
            | Self::InvalidKey(_) => None,
        }
    }
}
