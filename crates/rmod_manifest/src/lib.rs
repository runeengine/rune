//! Data model for `rmod.toml`, the manifest of a Rune mod.
//!
//! Parses the manifest and represents its contents (name, version, entry component,
//! supported Rune versions and dependencies) as structs, shared by the runtime, scribe and the
//! rmod registry. Packaging mods into archives lives in the `rmod` crate.
//!
//! A mod directory holds `rmod.toml` and the wasm component it names as its entry:
//!
//! ```toml
//! [mod]
//! name = "minimal_mod"
//! version = "0.1.0"
//! description = "A minimal mod"            # optional
//! entry = "minimal_mod.wasm"               # relative to rmod.toml
//!
//! [compat]                                 # optional
//! rune = "0.0.1"                           # Rune versions the mod works with
//!
//! [dependencies]                           # optional
//! physics = "1.2"                          # version requirements, resolved from the registry
//! ```
//!
//! In a mod directory, the version can be that of a `Cargo.toml` or a `package.json`, with
//! `version = { from = "Cargo.toml" }`. [`Manifest::from_mod_dir`] reads it from there. Packages
//! have the version itself, which [`inherit_version`] puts in.
//!
//! The format is a draft and will change.

mod inherit;

pub use inherit::inherit_version;

use semver::{Version, VersionReq};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

/// File name of the manifest inside a mod directory.
pub const MANIFEST_FILE_NAME: &str = "rmod.toml";

/// Contents of an `rmod.toml` file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    #[serde(rename = "mod")]
    pub module: ModInfo,
    #[serde(default)]
    pub compat: Compat,
    /// Mods this mod depends on, keyed by mod name.
    #[serde(default)]
    pub dependencies: BTreeMap<String, VersionReq>,
}

/// The `[mod]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModInfo {
    pub name: String,
    pub version: Version,
    pub description: Option<String>,
    /// Wasm component to load, relative to the directory containing `rmod.toml`.
    pub entry: PathBuf,
}

/// The `[compat]` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compat {
    /// Rune versions the mod works with.
    pub rune: Option<VersionReq>,
}

/// Whether `name` can be used as a mod name: non-empty and made only of lowercase ASCII
/// letters, digits, `_` and `-`, so that it is also a safe directory name.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

impl Manifest {
    /// Reads and parses the manifest at `path`, whose version can be [inherited](inherit_version).
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path = path.as_ref();
        let contents = std::fs::read_to_string(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        inherit_version(contents, path.parent().unwrap_or(Path::new("")))?.parse()
    }

    /// Reads and parses `rmod.toml` inside the mod directory `dir`.
    pub fn from_mod_dir(dir: impl AsRef<Path>) -> Result<Self, Error> {
        Self::from_path(dir.as_ref().join(MANIFEST_FILE_NAME))
    }

    fn validate(&self) -> Result<(), Error> {
        let name = &self.module.name;
        if !is_valid_name(name) {
            return Err(Error::Invalid(format!(
                "mod name `{name}` must only contain lowercase letters, digits, `_` and `-`"
            )));
        }
        // The entry must stay inside the mod directory.
        let entry = &self.module.entry;
        let inside = entry.components().count() > 0
            && entry
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
        if !inside {
            return Err(Error::Invalid(format!(
                "entry `{}` must be a relative path inside the mod directory",
                entry.display()
            )));
        }
        // Paths are listed one per line in a package's content hash.
        if entry.to_string_lossy().chars().any(char::is_control) {
            return Err(Error::Invalid(format!(
                "entry `{}` must not contain control characters",
                entry.display()
            )));
        }
        if entry == Path::new(MANIFEST_FILE_NAME) {
            return Err(Error::Invalid(format!(
                "entry must not be `{MANIFEST_FILE_NAME}` itself"
            )));
        }
        for dependency in self.dependencies.keys() {
            if !is_valid_name(dependency) {
                return Err(Error::Invalid(format!(
                    "dependency name `{dependency}` is not a valid mod name"
                )));
            }
        }
        Ok(())
    }
}

/// Parses a manifest that has its version itself, as those of packages do.
impl FromStr for Manifest {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let manifest: Self = toml::from_str(s).map_err(Error::Parse)?;
        manifest.validate()?;
        Ok(manifest)
    }
}

/// Error returned when a mod manifest cannot be read or parsed.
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
            Self::Parse(source) => write!(f, "failed to parse mod manifest: {source}"),
            Self::Invalid(message) => write!(f, "invalid mod manifest: {message}"),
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

    const MINIMAL: &str = r#"
        [mod]
        name = "minimal_mod"
        version = "0.1.0"
        entry = "minimal_mod.wasm"
    "#;

    #[test]
    fn parses_minimal_manifest() {
        let manifest: Manifest = MINIMAL.parse().unwrap();
        assert_eq!(manifest.module.name, "minimal_mod");
        assert_eq!(manifest.module.version, Version::new(0, 1, 0));
        assert_eq!(manifest.module.entry, Path::new("minimal_mod.wasm"));
        assert_eq!(manifest.compat.rune, None);
        assert!(manifest.dependencies.is_empty());
    }

    #[test]
    fn parses_full_manifest() {
        let manifest: Manifest = r#"
            [mod]
            name = "ui"
            version = "1.2.3"
            description = "UI widgets"
            entry = "bin/ui.wasm"

            [compat]
            rune = "0.0.1"

            [dependencies]
            physics = "1.2"
        "#
        .parse()
        .unwrap();
        assert_eq!(manifest.module.description.as_deref(), Some("UI widgets"));
        assert_eq!(
            manifest.compat.rune,
            Some(VersionReq::parse("0.0.1").unwrap())
        );
        assert_eq!(
            manifest.dependencies["physics"],
            VersionReq::parse("1.2").unwrap()
        );
    }

    #[test]
    fn rejects_invalid_name() {
        for name in ["", "Minimal", "my mod", "../evil"] {
            let toml = MINIMAL.replace("\"minimal_mod\"", &format!("{name:?}"));
            let err = toml.parse::<Manifest>().unwrap_err();
            assert!(matches!(err, Error::Invalid(_)), "{name:?}: {err}");
        }
    }

    #[test]
    fn rejects_entry_outside_mod_dir() {
        for entry in [
            "../evil.wasm",
            "/abs.wasm",
            "./",
            "",
            "rmod.toml",
            "a\nb.wasm",
        ] {
            let toml = MINIMAL.replace("\"minimal_mod.wasm\"", &format!("{entry:?}"));
            let err = toml.parse::<Manifest>().unwrap_err();
            assert!(matches!(err, Error::Invalid(_)), "{entry:?}: {err}");
        }
    }

    #[test]
    fn rejects_unknown_fields() {
        let err = format!("{MINIMAL}\n[extra]\nx = 1")
            .parse::<Manifest>()
            .unwrap_err();
        assert!(matches!(err, Error::Parse(_)), "{err}");
    }
}
