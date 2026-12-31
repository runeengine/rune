//! Data model for `rune.toml`, the Rune project manifest.
//!
//! Parses the manifest and represents its contents (such as the declared mods) as structs,
//! shared by the engine and by scribe, the mod package manager.
//!
//! ```toml
//! [project]
//! name = "minimal"                         # or in a scope: "@alice/minimal"
//! title = "Minimal"                        # what people see; optional
//! version = "0.1.0"
//! description = "A minimal Rune project"
//!
//! [compat]                                 # the runtimes it works with, any of which will do
//! rune = "0.3"                             # Rune versions it works with
//!
//! [mods]
//! physics = "@alice/physics@1.2"           # a mod of a registry, and the versions that will do
//! ui = "0.3"                               # a mod in the store whose own name is `ui`
//! my_mod = { path = "../my_mod" }          # local mod directory
//!
//! [runtime.rune]                           # settings that only Rune reads
//! ```
//!
//! In an rpak, the same file is called `rpak.toml` (see `docs/design/rpak-format.md`).
//!
//! The keys of `[mods]` are aliases: what the project calls each mod, whatever its own name is.

mod lock;

pub use lock::{LOCK_FILE_NAME, LockError, LockedMod, Lockfile, Source};

use rmod::{Compat, CompatError, RuntimeTables, ScopedRequirement};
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

/// What Rune is called among runtimes: in `[compat]` and `[runtime.<name>]` of projects and mods.
pub const RUNTIME_NAME: &str = "rune";

/// What the keywords start with that Rune adds to the JSON Schema of a mod's config. None of them
/// means anything yet, so all are refused.
pub const RESERVED_KEYWORDS: &[&str] = &["x-rune-"];

/// The Rune versions that something with `compat` works with: `None` for any. Fails if it is only
/// for other runtimes.
pub fn rune_versions(compat: &Compat) -> Result<Option<VersionReq>, CompatError> {
    compat.versions_of(RUNTIME_NAME)
}

/// Checks that `compat` says of Rune, if anything, which versions will do.
pub fn check_compat(compat: &Compat) -> Result<(), CompatError> {
    match rune_versions(compat) {
        Ok(_) | Err(CompatError::OtherRuntimes { .. }) => Ok(()),
        Err(e) => Err(e),
    }
}

/// The tables at the top level of a manifest. All other names are reserved for the format.
const TABLES: [&str; 4] = ["project", "compat", "mods", "runtime"];

/// Contents of a `rune.toml` file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    pub project: Project,
    #[serde(default)]
    pub compat: Compat,
    /// Mods the project depends on, by the aliases it gives them.
    #[serde(default)]
    pub mods: BTreeMap<String, ModDependency>,
    #[serde(default)]
    pub runtime: RuntimeTables,
}

/// The `[project]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Project {
    /// What identifies the project, written as the name of a mod is: `my_game`, or
    /// `@alice/my_game` in a scope. Whoever wrote the manifest chose the scope: it does not prove
    /// who made the project.
    pub name: String,
    /// What the project is called for people, in any characters.
    pub title: Option<String>,
    pub version: Version,
    pub description: Option<String>,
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

impl Project {
    /// What to call the project where people read it: its title, or else its name.
    pub fn display_name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.name)
    }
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

    /// The Rune versions the project works with (`compat.rune`), which `rune run` picks a toolchain
    /// by. `None` accepts any version. Fails with [`Error::Compat`] if it is only for other
    /// runtimes.
    pub fn rune(&self) -> Result<Option<VersionReq>, Error> {
        rune_versions(&self.compat).map_err(Error::Compat)
    }

    fn validate(&self) -> Result<(), Error> {
        let name = &self.project.name;
        if !rmod::is_valid_name(name) {
            return Err(Error::Invalid(invalid_name(name)));
        }
        check_compat(&self.compat).map_err(Error::Compat)?;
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

/// Why `name` cannot be the name of a project.
pub fn invalid_name(name: &str) -> String {
    format!(
        "project name {name:?} must only contain lowercase letters, digits, `_` and `-`, after a \
         scope if it has one (`@scope/name`); what people see goes in `title`"
    )
}

/// Checks that `manifest_toml` has no table at its top level that the format does not have. Reading
/// a manifest ignores them.
pub fn check_top_level(manifest_toml: &str) -> Result<(), Error> {
    let table: toml::Table = manifest_toml.parse().map_err(Error::Parse)?;
    match table.keys().find(|key| !TABLES.contains(&key.as_str())) {
        Some(key) => Err(Error::Invalid(format!(
            "unknown table or key {key:?} at the top level; what only one runtime reads goes in \
             `[runtime.<name>]`"
        ))),
        None => Ok(()),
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
    /// The project is for other runtimes than Rune, or does not say well for which versions of it.
    Compat(CompatError),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "failed to read {}: {source}", path.display()),
            Self::Parse(source) => write!(f, "failed to parse manifest: {source}"),
            Self::Invalid(message) => write!(f, "invalid manifest: {message}"),
            Self::Compat(source) => write!(f, "the project {source}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::Parse(source) => Some(source),
            Self::Invalid(_) | Self::Compat(_) => None,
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
    fn a_project_can_be_for_several_runtimes() {
        let parse = |tables: &str| {
            format!("[project]\nname = \"game\"\nversion = \"0.1.0\"\n{tables}")
                .parse::<Manifest>()
                .unwrap()
        };
        assert_eq!(parse("").rune().unwrap(), None);
        // Where it was before `[compat]`: not read.
        assert_eq!(parse("rune = \"0.3\"").rune().unwrap(), None);
        let both = parse("[compat]\nrune = \"0.3\"\nother = \"1\"\n[runtime.other]\na = 1\n");
        assert_eq!(
            both.rune().unwrap(),
            Some(VersionReq::parse("0.3").unwrap())
        );
        assert_eq!(
            parse("[compat]\nother = \"1\"")
                .rune()
                .unwrap_err()
                .to_string(),
            "the project works with `other`, not with `rune`"
        );
    }

    #[test]
    fn a_project_has_a_name_and_a_title() {
        let parse = |project: &str| {
            format!("[project]\nversion = \"0.1.0\"\n{project}").parse::<Manifest>()
        };
        let project = parse("name = \"@alice/my_game\"\ntitle = \"My \\\"Game\\\": J\\u00f6r/2\"")
            .unwrap()
            .project;
        assert_eq!(project.name, "@alice/my_game");
        assert_eq!(project.display_name(), "My \"Game\": J\u{f6}r/2");
        let project = parse("name = \"my-game2\"").unwrap().project;
        assert_eq!(project.display_name(), "my-game2");
        for name in ["", "My Game", "../up", "@alice", "@alice/a/b", "alice/a"] {
            let error = parse(&format!("name = \"{name}\"")).unwrap_err();
            assert!(error.to_string().contains("`title`"), "{name}: {error}");
        }
    }

    #[test]
    fn the_top_level_is_reserved() {
        let project = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n";
        check_top_level(&format!(
            "{project}[compat]\n[mods]\n[runtime.other]\na = 1\n"
        ))
        .unwrap();
        let error = check_top_level(&format!("{project}[other]\na = 1\n")).unwrap_err();
        assert!(error.to_string().contains("\"other\""), "{error}");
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

    #[test]
    fn what_is_said_of_rune_has_to_be_versions() {
        let parse = |compat: &str| {
            format!("[project]\nname = \"a\"\nversion = \"0.1.0\"\n[compat]\n{compat}")
                .parse::<Manifest>()
        };
        parse("other = \"stone age\"").unwrap();
        let error = parse("rune = \"new\"").unwrap_err().to_string();
        assert!(error.contains("`rune` \"new\", which is not"), "{error}");
    }
}
