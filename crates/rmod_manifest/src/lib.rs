//! Data model for `rmod.toml`, the manifest of a mod.
//!
//! Parses the manifest and represents its contents (name, version, entry component,
//! the runtimes it works with and dependencies) as structs, shared by runtimes, scribe and the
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
//! [compat]                                 # optional: the runtimes it works with
//! some-runtime = "0.3"                     # and the versions of each that will do
//!
//! [runtime.some-runtime]                   # optional: settings that only that runtime reads
//!
//! [config]                                 # optional: the mod takes a config
//! schema = "config.schema.json"            # JSON Schema of it, relative to rmod.toml
//!
//! [dependencies]                           # optional
//! physics = "@alice/physics@1.2"           # a mod of a registry, and the versions that will do
//! ```
//!
//! A mod has a bare name, or one in a scope, such as `@alice/minimal_mod`. The keys of
//! `[dependencies]` are aliases, which nothing outside the manifest sees. `physics = "1.2"` is the
//! mod whose own name is the bare `physics`.
//!
//! In a mod directory, the version can be that of a `Cargo.toml` or a `package.json`, with
//! `version = { from = "Cargo.toml" }`. [`Manifest::from_mod_dir`] reads it from there. Packages
//! have the version itself, which [`inherit_version`] puts in.
//!
//! The format is a draft and will change. It is described in `docs/design/rmod-format.md`.

mod compat;
mod inherit;
mod name;

pub use compat::{Compat, NotForRuntime, RuntimeTables, is_valid_runtime_name};
pub use inherit::inherit_version;
pub use name::{ScopedRequirement, is_valid_bare_name, is_valid_name, is_valid_scope, split_scope};

use semver::{Version, VersionReq};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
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
    #[serde(default)]
    pub runtime: RuntimeTables,
    /// What the mod takes from the project, if it takes a config.
    pub config: Option<ConfigInfo>,
    /// Mods this mod depends on, by their own names, not the aliases the manifest gives them.
    #[serde(default, deserialize_with = "read_dependencies")]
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

/// The `[config]` table, of a mod that takes a config.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigInfo {
    /// JSON Schema of the config, relative to the directory containing `rmod.toml`.
    pub schema: PathBuf,
}

/// Reads `[dependencies]`, whose keys are the aliases this mod gives the mods it depends on. The
/// aliases of others differ, so only the mods' own names are kept.
fn read_dependencies<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, VersionReq>, D::Error> {
    let mut dependencies = BTreeMap::new();
    for (alias, requirement) in BTreeMap::<String, String>::deserialize(deserializer)? {
        if !is_valid_bare_name(&alias) {
            return Err(D::Error::custom(invalid_alias(&alias)));
        }
        let (name, version) = if requirement.starts_with('@') {
            let requirement: ScopedRequirement = requirement.parse().map_err(D::Error::custom)?;
            (requirement.name, requirement.version)
        } else {
            let version = VersionReq::parse(&requirement).map_err(|e| {
                D::Error::custom(format!(
                    "`{requirement}`, for `{alias}`, is not a version requirement: {e}"
                ))
            })?;
            (alias, version)
        };
        if dependencies.contains_key(&name) {
            return Err(D::Error::custom(format!(
                "`{name}` is given more than once"
            )));
        }
        dependencies.insert(name, version);
    }
    Ok(dependencies)
}

/// Why `alias`, a key of a manifest, cannot be the alias of a mod.
pub fn invalid_alias(alias: &str) -> String {
    let mut message = format!("`{alias}` must only contain lowercase letters, digits, `_` and `-`");
    if let (Some(_), bare) = split_scope(alias) {
        message += &format!("; a mod in a scope is written `{bare} = \"{alias}@1.2\"`");
    }
    message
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
                "mod name `{name}` must only contain lowercase letters, digits, `_` and `-`, \
                 after a scope if it has one (`@scope/name`)"
            )));
        }
        let entry = &self.module.entry;
        check_file("entry", entry)?;
        if let Some(ConfigInfo { schema }) = &self.config {
            check_file("config schema", schema)?;
            // One file, or a file that would have to be a directory too. Without case, since some
            // file systems do not tell names apart by it.
            let [a, b] =
                [entry, schema].map(|path| PathBuf::from(path.as_os_str().to_ascii_lowercase()));
            if a.starts_with(&b) || b.starts_with(&a) {
                return Err(Error::Invalid(format!(
                    "entry `{}` and config schema `{}` cannot both be files",
                    entry.display(),
                    schema.display()
                )));
            }
        }
        Ok(())
    }
}

/// Checks `path`, which the manifest names as the mod's `what`: a file of the mod besides
/// `rmod.toml`.
fn check_file(what: &str, path: &Path) -> Result<(), Error> {
    // It must stay inside the mod directory.
    let inside = path.components().count() > 0
        && path.components().all(|c| matches!(c, Component::Normal(_)));
    if !inside {
        return Err(Error::Invalid(format!(
            "{what} `{}` must be a relative path inside the mod directory",
            path.display()
        )));
    }
    // Paths are listed one per line in a package's content hash.
    if path.to_string_lossy().chars().any(char::is_control) {
        return Err(Error::Invalid(format!(
            "{what} `{}` must not contain control characters",
            path.display()
        )));
    }
    let first = path.components().next().expect("it has components");
    if first.as_os_str().eq_ignore_ascii_case(MANIFEST_FILE_NAME) {
        return Err(Error::Invalid(format!(
            "{what} must not be `{MANIFEST_FILE_NAME}` itself"
        )));
    }
    Ok(())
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
        assert_eq!(manifest.compat.versions("some"), Ok(None));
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
            some = "0.0.1"
            other = "1"

            [runtime.other]
            setting = true

            [dependencies]
            physics = "1.2"
        "#
        .parse()
        .unwrap();
        assert_eq!(manifest.module.description.as_deref(), Some("UI widgets"));
        assert_eq!(
            manifest.compat.versions("some"),
            Ok(Some(&VersionReq::parse("0.0.1").unwrap()))
        );
        assert_eq!(
            manifest.dependencies["physics"],
            VersionReq::parse("1.2").unwrap()
        );
    }

    #[test]
    fn dependencies_are_known_by_their_own_names() {
        let parse = |dependencies: &str| {
            format!("{MINIMAL}\n[dependencies]\n{dependencies}").parse::<Manifest>()
        };
        let manifest =
            parse("physics = \"@alice/physics@1.2\"\nui = \"@bob/ui@>=1, <3\"\nbare = \"1\"\n")
                .unwrap();
        let names: Vec<_> = manifest.dependencies.keys().collect();
        assert_eq!(names, ["@alice/physics", "@bob/ui", "bare"]);
        assert_eq!(
            manifest.dependencies["@bob/ui"],
            VersionReq::parse(">=1, <3").unwrap()
        );

        for (dependencies, expected) in [
            ("a = \"@alice/ui@1\"\nb = \"@alice/ui@2\"", "more than once"),
            ("a = \"@alice/ui\"", "which versions"),
            ("a = \"new\"", "not a version requirement"),
            ("\"@alice/ui\" = \"1\"", "`ui = \"@alice/ui@1.2\"`"),
            ("\"../a\" = \"1\"", "must only contain"),
        ] {
            let error = parse(dependencies).unwrap_err().to_string();
            assert!(error.contains(expected), "{dependencies}: {error}");
        }
    }

    #[test]
    fn a_name_can_be_in_a_scope() {
        let manifest: Manifest = MINIMAL
            .replace("\"minimal_mod\"", "\"@alice/minimal_mod\"")
            .parse()
            .unwrap();
        assert_eq!(manifest.module.name, "@alice/minimal_mod");
    }

    #[test]
    fn rejects_invalid_name() {
        for name in [
            "",
            "Minimal",
            "my mod",
            "../evil",
            "@alice",
            "@alice/../evil",
        ] {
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
    fn a_mod_can_take_a_config() {
        let parse =
            |schema: &str| format!("{MINIMAL}\n[config]\nschema = {schema:?}").parse::<Manifest>();
        assert_eq!(MINIMAL.parse::<Manifest>().unwrap().config, None);
        let config = parse("schemas/config.json").unwrap().config.unwrap();
        assert_eq!(config.schema, Path::new("schemas/config.json"));

        for (schema, expected) in [
            ("../config.json", "inside the mod directory"),
            ("/config.json", "inside the mod directory"),
            ("", "inside the mod directory"),
            ("a\nb.json", "control characters"),
            ("rmod.toml", "itself"),
            ("Rmod.toml", "itself"),
            ("minimal_mod.wasm", "cannot both be files"),
            ("Minimal_Mod.wasm", "cannot both be files"),
            ("minimal_mod.wasm/config.json", "cannot both be files"),
        ] {
            let error = parse(schema).unwrap_err().to_string();
            assert!(error.contains(expected), "{schema:?}: {error}");
        }

        for config in ["", "schema = \"a.json\"\nfile = \"b\""] {
            let toml = format!("{MINIMAL}\n[config]\n{config}");
            assert!(toml.parse::<Manifest>().is_err(), "{config}");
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
