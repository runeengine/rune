//! Data model for `rune.toml`, the Rune project manifest.
//!
//! Parses the manifest and represents its contents (such as the declared mods) as structs,
//! shared by the engine and by scribe, the mod package manager.
//!
//! ```toml
//! [project]
//! name = "minimal"
//! version = "0.1.0"
//! description = "A minimal Rune project"
//! rune = "0.3"                             # Rune versions it works with
//!
//! [mods]
//! physics = "1.2"                          # version requirement
//! ui = { version = "0.3" }                 # same, as a table
//! my_mod = { path = "../my_mod" }          # local mod directory
//! ```

mod lock;

pub use lock::{LOCK_FILE_NAME, LockError, LockedMod, Lockfile, Source};

use semver::{Version, VersionReq};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// File name of the manifest inside a project directory.
pub const MANIFEST_FILE_NAME: &str = "rune.toml";

/// Contents of a `rune.toml` file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    pub project: Project,
    /// Mods the project depends on, keyed by mod name.
    #[serde(default)]
    pub mods: BTreeMap<String, ModDependency>,
}

/// The `[project]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Project {
    pub name: String,
    pub version: Version,
    pub description: Option<String>,
    /// The Rune versions the project works with, which `rune run` picks a toolchain by.
    /// `None` accepts any version.
    pub rune: Option<VersionReq>,
}

/// One entry of the `[mods]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ModDependency {
    /// `name = "1.2"`: a version requirement resolved from the registry.
    Simple(VersionReq),
    /// `name = { version = "1.2", path = "../name" }`.
    Detailed(DetailedModDependency),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DetailedModDependency {
    /// Version requirement resolved from the registry.
    pub version: Option<VersionReq>,
    /// Path to a local mod's directory (not to a `.wasm` file), relative to the directory
    /// containing `rune.toml`.
    pub path: Option<PathBuf>,
}

impl ModDependency {
    /// The version requirement, if the dependency has one.
    pub fn version(&self) -> Option<&VersionReq> {
        match self {
            Self::Simple(version) => Some(version),
            Self::Detailed(detailed) => detailed.version.as_ref(),
        }
    }

    /// The local mod directory, if the dependency is a local mod.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Simple(_) => None,
            Self::Detailed(detailed) => detailed.path.as_deref(),
        }
    }
}

impl Manifest {
    /// Reads and parses the manifest at `path`.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let contents = std::fs::read_to_string(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        contents.parse()
    }

    /// Reads and parses `rune.toml` inside the project directory `dir`.
    pub fn from_project_dir(dir: impl AsRef<Path>) -> Result<Self, Error> {
        Self::from_path(dir.as_ref().join(MANIFEST_FILE_NAME))
    }

    fn validate(&self) -> Result<(), Error> {
        for (name, dependency) in &self.mods {
            if dependency.version().is_none() && dependency.path().is_none() {
                return Err(Error::Invalid(format!(
                    "mod `{name}` must specify `version` or `path`"
                )));
            }
        }
        Ok(())
    }
}

impl FromStr for Manifest {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let manifest: Self = toml::from_str(s).map_err(Error::Parse)?;
        manifest.validate()?;
        Ok(manifest)
    }
}

/// Error returned when a manifest cannot be read or parsed.
#[derive(Debug)]
pub enum Error {
    /// The manifest file could not be read.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The manifest is not valid TOML or does not match the expected structure.
    Parse(toml::de::Error),
    /// The manifest parsed but its contents are inconsistent.
    Invalid(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "failed to read {}: {source}", path.display()),
            Self::Parse(source) => write!(f, "failed to parse manifest: {source}"),
            Self::Invalid(message) => write!(f, "invalid manifest: {message}"),
        }
    }
}

impl std::error::Error for Error {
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

    #[test]
    fn parses_full_manifest() {
        let manifest: Manifest = r#"
            [project]
            name = "minimal"
            version = "0.1.0"
            description = "A minimal Rune project"

            [mods]
            physics = "1.2"
            ui = { version = "0.3" }
            my_mod = { path = "../my_mod" }
        "#
        .parse()
        .unwrap();

        assert_eq!(manifest.project.name, "minimal");
        assert_eq!(manifest.project.version, Version::new(0, 1, 0));
        assert_eq!(
            manifest.project.description.as_deref(),
            Some("A minimal Rune project")
        );

        let physics = &manifest.mods["physics"];
        assert_eq!(physics.version(), Some(&VersionReq::parse("1.2").unwrap()));
        assert_eq!(physics.path(), None);

        let ui = &manifest.mods["ui"];
        assert_eq!(ui.version(), Some(&VersionReq::parse("0.3").unwrap()));

        let my_mod = &manifest.mods["my_mod"];
        assert_eq!(my_mod.version(), None);
        assert_eq!(my_mod.path(), Some(Path::new("../my_mod")));
    }

    #[test]
    fn mods_table_is_optional() {
        let manifest: Manifest = r#"
            [project]
            name = "empty"
            version = "1.0.0"
        "#
        .parse()
        .unwrap();

        assert!(manifest.mods.is_empty());
        assert_eq!(manifest.project.description, None);
    }

    #[test]
    fn parses_hello_world_example_project() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../rune/examples/minimal_run/projects/hello_world");
        let manifest = Manifest::from_project_dir(dir).unwrap();

        assert_eq!(manifest.project.name, "hello_world");
        assert_eq!(
            manifest.mods["minimal_mod"].path(),
            Some(Path::new("mods/minimal_mod"))
        );
    }

    #[test]
    fn rejects_missing_project() {
        let err = "[mods]\nphysics = \"1\"".parse::<Manifest>().unwrap_err();
        assert!(matches!(err, Error::Parse(_)), "{err}");
    }

    #[test]
    fn rejects_invalid_version() {
        let err = r#"
            [project]
            name = "bad"
            version = "not a version"
        "#
        .parse::<Manifest>()
        .unwrap_err();
        assert!(matches!(err, Error::Parse(_)), "{err}");
    }

    #[test]
    fn rejects_mod_without_version_or_path() {
        let err = r#"
            [project]
            name = "bad"
            version = "0.1.0"

            [mods]
            physics = {}
        "#
        .parse::<Manifest>()
        .unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{err}");
    }
}
