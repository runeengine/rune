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
//! physics = "@alice/physics@1.2"           # a mod of a registry, and the versions that will do
//! ui = "0.3"                               # a mod in the store whose own name is `ui`
//! my_mod = { path = "../my_mod" }          # local mod directory
//! ```
//!
//! The keys of `[mods]` are aliases: what the project calls each mod, whatever its own name is.

mod lock;

pub use lock::{LOCK_FILE_NAME, LockError, LockedMod, Lockfile, Source};

use rmod::ScopedRequirement;
use semver::{Version, VersionReq};
use serde::de::value::MapAccessDeserializer;
use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// File name of the manifest inside a project directory.
pub const MANIFEST_FILE_NAME: &str = "rune.toml";

/// Contents of a `rune.toml` file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    pub project: Project,
    /// Mods the project depends on, by the aliases it gives them.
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModDependency {
    /// `alias = "@scope/name@1.2"`: a mod of a registry.
    Scoped(ScopedRequirement),
    /// `name = "1.2"`: a mod in the store, whose own name is the key.
    Simple(VersionReq),
    /// `name = { version = "1.2" }`, the same as `name = "1.2"`, or `alias = { path = "../dir" }`.
    Detailed(DetailedModDependency),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DetailedModDependency {
    /// Versions that will do of the mod whose own name is the key.
    #[serde(default, deserialize_with = "read_bare_version")]
    pub version: Option<VersionReq>,
    /// Path to a local mod's directory (not to a `.wasm` file), relative to the directory
    /// containing `rune.toml`.
    pub path: Option<PathBuf>,
}

impl<'de> Deserialize<'de> for ModDependency {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DependencyVisitor;

        impl<'de> Visitor<'de> for DependencyVisitor {
            type Value = ModDependency;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("`\"@scope/name@version\"` or `{ path = \"...\" }`")
            }

            fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<Self::Value, E> {
                if s.starts_with('@') {
                    s.parse().map(ModDependency::Scoped).map_err(E::custom)
                } else {
                    parse_version(s).map(ModDependency::Simple)
                }
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                DetailedModDependency::deserialize(MapAccessDeserializer::new(map))
                    .map(ModDependency::Detailed)
            }
        }

        deserializer.deserialize_any(DependencyVisitor)
    }
}

fn parse_version<E: serde::de::Error>(s: &str) -> Result<VersionReq, E> {
    VersionReq::parse(s).map_err(|e| E::custom(format!("`{s}` is not a version requirement: {e}")))
}

fn read_bare_version<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<VersionReq>, D::Error> {
    let version = String::deserialize(deserializer)?;
    if version.starts_with('@') {
        return Err(D::Error::custom(format!(
            "a mod in a scope is written without a table: `\"{version}\"`"
        )));
    }
    parse_version(&version).map(Some)
}

impl ModDependency {
    /// The mod's own name, which `rune.lock` and other mods know it by, when it is declared
    /// under `alias`. `None` for a local mod: only its `rmod.toml` says it.
    pub fn name<'a>(&'a self, alias: &'a str) -> Option<&'a str> {
        match self {
            Self::Scoped(scoped) => Some(&scoped.name),
            _ if self.path().is_some() => None,
            _ => Some(alias),
        }
    }

    /// The version requirement, if the dependency has one.
    pub fn version(&self) -> Option<&VersionReq> {
        match self {
            Self::Scoped(scoped) => Some(&scoped.version),
            Self::Simple(version) => Some(version),
            Self::Detailed(detailed) => detailed.version.as_ref(),
        }
    }

    /// The local mod directory, if the dependency is a local mod.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::Scoped(_) | Self::Simple(_) => None,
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
        let mut aliases = HashMap::new();
        for (name, dependency) in &self.mods {
            if !rmod::is_valid_bare_name(name) {
                return Err(Error::Invalid(rmod::invalid_alias(name)));
            }
            if let Some(own) = dependency.name(name)
                && let Some(other) = aliases.insert(own, name)
            {
                return Err(Error::Invalid(format!(
                    "`{other}` and `{name}` are the same mod, `{own}`"
                )));
            }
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

    fn with_mods(mods: &str) -> Result<Manifest, Error> {
        format!("[project]\nname = \"game\"\nversion = \"0.1.0\"\n[mods]\n{mods}").parse()
    }

    #[test]
    fn mods_have_aliases() {
        let manifest = with_mods(
            "physics = \"@alice/physics@1.2\"\nphysics2 = \"@bob/physics@>=1.2, <2\"\n\
             ui = \"0.3\"\nmy_mod = { path = \"../my_mod\" }\n",
        )
        .unwrap();
        let name = |alias: &'static str| manifest.mods[alias].name(alias);
        assert_eq!(name("physics"), Some("@alice/physics"));
        assert_eq!(name("physics2"), Some("@bob/physics"));
        assert_eq!(name("ui"), Some("ui"));
        assert_eq!(name("my_mod"), None);
        assert_eq!(
            manifest.mods["physics2"].version(),
            Some(&VersionReq::parse(">=1.2, <2").unwrap())
        );
    }

    #[test]
    fn mods_that_are_written_wrong_say_how_to_write_them() {
        for (mods, expected) in [
            ("a = \"@alice/ui\"", "`@alice/ui@1.2`"),
            ("a = \"new\"", "`new` is not a version requirement"),
            ("a = { version = \"@alice/ui@1\" }", "without a table"),
            ("a = { version = \"new\" }", "not a version requirement"),
            ("a = 1", "@scope/name@version"),
            ("\"@alice/ui\" = \"1\"", "`ui = \"@alice/ui@1.2\"`"),
            ("\"../a\" = { path = \"a\" }", "must only contain"),
            (
                "a = \"@alice/ui@1\"\nb = \"@alice/ui@2\"",
                "`a` and `b` are the same mod, `@alice/ui`",
            ),
        ] {
            let error = with_mods(mods).unwrap_err().to_string();
            assert!(error.contains(expected), "{mods}: {error}");
        }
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
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/projects/hello_world");
        let manifest = Manifest::from_project_dir(dir).unwrap();

        assert_eq!(manifest.project.name, "hello_world");
        assert_eq!(
            manifest.mods["minimal_mod"].path(),
            Some(Path::new("../../mods/minimal_mod"))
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
