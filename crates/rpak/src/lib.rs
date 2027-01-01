//! The rpak package format.
//!
//! An rpak is a packaged project (a game or an application) of a runtime, such as Rune, that can
//! be published to the rpak registry, downloaded and run by the rpak launcher. It bundles the project's
//! manifest and lockfile, called [`MANIFEST_NAME`] and [`LOCK_NAME`] there, its assets, every mod
//! it declares, the configs it gives them and its scenes, so that running it needs neither a registry
//! nor a mod store.
//!
//! A [`Package`] is held in memory: this crate is also used where there is no file system, such as
//! in a browser. Only [`Package::from_project_dir`], [`read_configs`], [`read_scenes`] and
//! [`Package::unpack`] use files. The format is a draft and will change.

mod configs;
mod ignore_file;
mod package;

pub use configs::{CONFIG_DIR, SCENES_DIR, config_path, read_configs, read_scenes, scene_path};
pub use ignore_file::list_assets;
pub use package::{
    ARCHIVE_EXTENSION, ASSETS_DIR, DEPENDENCIES_DIR, LOCK_NAME, Limits, MANIFEST_NAME, MODS_DIR,
    Package,
};
pub use rmod::config_to_json;
pub use rpak_manifest::{Action, Components, Entity, PartOfMod, ProjectFiles, Scene, When};

use std::fmt;
use std::path::PathBuf;

/// File of a project directory that says which assets are left out of its rpak, as `.gitignore`
/// does for Git. Hidden files, `Thumbs.db` and `desktop.ini` are, unless it takes them back (`!`).
pub const IGNORE_FILE_NAME: &str = ".rpakignore";

/// A file left out of a package (see [`IGNORE_FILE_NAME`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excluded {
    /// Its path in the project directory, with components joined with `/`.
    pub path: String,
    pub size: u64,
}

/// Error returned when a package cannot be built or read.
#[derive(Debug)]
pub enum Error {
    /// A file or directory could not be read or written.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The project's `.rpakignore` is invalid.
    Ignore(String),
    /// The package's manifest is invalid.
    Manifest(rpak_manifest::Error),
    /// The package's lockfile is invalid.
    Lockfile(rpak_manifest::LockError),
    /// A bundled mod is invalid.
    Mod { name: String, source: rmod::Error },
    /// The bundled mods are not those the project declares.
    Mods(String),
    /// There is a config for something that is not a mod taking one.
    Config(String),
    /// A scene has a name that it cannot have.
    Scene(String),
    /// An asset has a path that not every system can have.
    Asset(String),
    /// An archive is malformed or holds files that do not belong in one.
    InvalidArchive(String),
    /// An archive expands to more than the allowed size.
    TooLarge { limit: u64 },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Ignore(message) => write!(f, "{IGNORE_FILE_NAME}: {message}"),
            Self::Manifest(source) => source.fmt(f),
            Self::Lockfile(source) => source.fmt(f),
            Self::Mod { name, source } => write!(f, "mod `{name}`: {source}"),
            Self::Mods(message)
            | Self::Config(message)
            | Self::Scene(message)
            | Self::Asset(message) => f.write_str(message),
            Self::InvalidArchive(message) => write!(f, "invalid rpak archive: {message}"),
            Self::TooLarge { limit } => {
                write!(f, "rpak archive expands to more than {limit} bytes")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Manifest(source) => Some(source),
            Self::Lockfile(source) => Some(source),
            Self::Mod { source, .. } => Some(source),
            _ => None,
        }
    }
}
