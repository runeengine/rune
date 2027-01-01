//! The rmod package format.
//!
//! An rmod is a packaged mod that can be published to the rmod registry and declared
//! as a dependency in a project's manifest, where scribe resolves it.
//!
//! The mod manifest (`rmod.toml`) is defined in [`rmod_manifest`] and re-exported here, so
//! code that handles packages can use `rmod::Manifest`. This crate adds packaging: a
//! [`Package`] is read from a mod directory or an archive, and written as either.
//!
//! A mod is identified by the [`ContentHash`] of its files, which lockfiles and the store
//! record. An archive's [`Checksum`] only checks a download before it is unpacked: it
//! depends on how the archive was built, so it is not the mod's identity.
//!
//! ```no_run
//! use rmod::{Checksum, Limits, Package};
//!
//! let package = Package::from_mod_dir("mods/physics")?;
//! let hash = package.content_hash();
//! let archive = package.to_archive();
//! let checksum = Checksum::of(&archive);
//!
//! // Elsewhere, after downloading `archive`:
//! assert!(checksum.matches(&archive));
//! let package = Package::from_archive(&archive, Limits::default())?;
//! assert_eq!(package.content_hash(), hash);
//! package.unpack("store/physics/1.2.0")?;
//! # Ok::<(), rmod::Error>(())
//! ```

mod asset;
mod checksum;
#[cfg(feature = "config")]
mod config_schema;
mod content_hash;
#[cfg(feature = "config")]
mod embed;
#[cfg(feature = "config")]
mod fit;
mod keywords;
#[cfg(feature = "config")]
mod outline;
mod package;
mod passing;
#[cfg(feature = "config")]
mod project_only;

pub use asset::{ASSET_FILE, ASSET_IMAGE, ASSET_KEYWORD};
pub use checksum::{Checksum, ParseChecksumError};
#[cfg(feature = "config")]
pub use config_schema::{
    About, ConfigError, ConfigSchema, check as check_config_schema, check_component_schema,
};
pub use content_hash::ContentHash;
#[cfg(feature = "config")]
pub use embed::embed;
#[cfg(feature = "config")]
pub use fit::Fit;
pub use keywords::Keywords;
#[cfg(feature = "config")]
pub use outline::{Inside, Outline, OutlineItem, outline};
pub use package::{ARCHIVE_EXTENSION, Limits, Package};
pub use passing::{Configs, Origin, PassError, Writer};
pub use rmod_manifest::{
    ActionInfo, Compat, ComponentInfo, ConfigInfo, Dependency, Error as ManifestError, Item,
    MANIFEST_FILE_NAME, Manifest, ModInfo, NotForRuntime, RuntimeTables, SchemaOf,
    ScopedRequirement, SignalInfo, check_path, config_to_json, inherit_version, invalid_alias,
    is_valid_bare_name, is_valid_name, is_valid_runtime_name, is_valid_scope, item_key,
    split_scope,
};

use std::fmt;
use std::path::PathBuf;

/// Error returned when a package cannot be read or written.
#[derive(Debug)]
pub enum Error {
    /// A file or directory could not be accessed.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The package's `rmod.toml` is invalid.
    Manifest(ManifestError),
    /// A mod directory does not contain the entry its `rmod.toml` names.
    MissingEntry { path: PathBuf },
    /// A mod directory does not contain a schema its `rmod.toml` names.
    MissingSchema { of: SchemaOf, path: PathBuf },
    /// A schema of a mod, at `path` in the mod directory, is not one that can be published.
    InvalidSchema {
        of: SchemaOf,
        path: PathBuf,
        reason: String,
    },
    /// An archive is malformed, or holds other files than `rmod.toml` and those it names.
    InvalidArchive(String),
    /// An archive expands to more than the allowed size.
    TooLarge { limit: u64 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Manifest(source) => source.fmt(f),
            Self::MissingEntry { path } => write!(f, "mod entry {} does not exist", path.display()),
            Self::MissingSchema { of, path } => {
                write!(f, "{of} {} does not exist", path.display())
            }
            Self::InvalidSchema { of, path, reason } => {
                write!(f, "invalid {of} `{}`: {reason}", path.display())
            }
            Self::InvalidArchive(message) => write!(f, "invalid rmod archive: {message}"),
            Self::TooLarge { limit } => {
                write!(f, "rmod archive expands to more than {limit} bytes")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Manifest(source) => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parses_minimal_mod_example() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/mods/minimal_mod");
        let manifest = Manifest::from_mod_dir(dir).unwrap();
        assert_eq!(manifest.module.name, "minimal_mod");
    }
}
