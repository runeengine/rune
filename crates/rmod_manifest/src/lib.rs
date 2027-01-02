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
//! [components.enemy]                       # optional: a component that others can give entities
//! schema = "enemy.schema.json"             # JSON Schema of its values
//!
//! [actions.pause]                          # optional: what projects can tell the mod to do
//!
//! [dependencies]                           # optional
//! physics = "@alice/physics@1.2"           # a mod of a registry, and the versions that will do
//! ```
//!
//! A mod has a bare name, or one in a scope, such as `@alice/minimal_mod`. The keys of
//! `[dependencies]` are aliases, which nothing outside the manifest sees. `physics = "1.2"` is the
//! mod whose own name is the bare `physics`. Written as a table, a dependency can be given a config:
//!
//! ```toml
//! [dependencies.physics]
//! package = "@alice/physics"
//! version = "1.2"
//! config = { gravity = 9.8 }               # what this mod decides
//! bind = { max_speed = "speed_limit" }     # its item = the item of this mod's own config
//! ```
//!
//! In a mod directory, the version can be that of a `Cargo.toml` or a `package.json`, with
//! `version = { from = "Cargo.toml" }`. [`Manifest::from_mod_dir`] reads it from there. Packages
//! have the version itself, which [`inherit_version`] puts in.
//!
//! The format is a draft and will change. It is described in `docs/spec/rmod.md`.

mod compat;
mod dependency;
mod inherit;
mod item;
mod name;
mod path;

pub use compat::{Compat, NotForRuntime, RuntimeTables, is_valid_runtime_name};
pub use dependency::Dependency;
pub use inherit::inherit_version;
pub use item::{Item, config_to_json, item_key};
pub use name::{ScopedRequirement, is_valid_bare_name, is_valid_name, is_valid_scope, split_scope};
pub use path::check_path;

use semver::{Version, VersionReq};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// File name of the manifest inside a mod directory.
pub const MANIFEST_FILE_NAME: &str = "rmod.toml";

/// Most components a mod can name.
const MAX_COMPONENTS: usize = 64;

/// Most signals, and most actions, a component can have, and most actions a mod itself.
const MAX_SIGNALS: usize = 64;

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
    /// The components of the mod that others can give entities, by their names.
    #[serde(default)]
    pub components: BTreeMap<String, ComponentInfo>,
    /// What the mod itself can be told to do, by the names of the actions.
    #[serde(default)]
    pub actions: BTreeMap<String, ActionInfo>,
    /// Mods this mod depends on, by their own names, not the aliases the manifest gives them.
    #[serde(default, deserialize_with = "dependency::read_dependencies")]
    pub dependencies: BTreeMap<String, Dependency>,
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

/// A `[components.<name>]` table.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentInfo {
    /// JSON Schema of its values, relative to the directory containing `rmod.toml`.
    pub schema: PathBuf,
    /// What an entity with it says has happened, by the names of the signals. A project joins them to actions.
    #[serde(default)]
    pub signals: BTreeMap<String, SignalInfo>,
    /// What an entity with it can be told to do, by the names of the actions.
    #[serde(default)]
    pub actions: BTreeMap<String, ActionInfo>,
}

/// A signal of a [component](ComponentInfo).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalInfo {
    /// When it is given, for people.
    pub description: Option<String>,
}

/// An action of a [component](ComponentInfo), or of a whole mod.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionInfo {
    /// What it does, for people.
    pub description: Option<String>,
}

/// What a schema that a manifest names is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaOf {
    Config,
    /// The component of this name.
    Component(String),
}

impl fmt::Display for SchemaOf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Config => f.write_str("config schema"),
            Self::Component(name) => write!(f, "schema of component `{name}`"),
        }
    }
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

    /// The mods this mod depends on, by their own names, and the versions of each that will do.
    pub fn requirements(&self) -> BTreeMap<String, VersionReq> {
        let dependencies = self.dependencies.iter();
        dependencies
            .map(|(name, dependency)| (name.clone(), dependency.version.clone()))
            .collect()
    }

    /// Every schema the manifest names, and its path relative to the directory containing `rmod.toml`.
    pub fn schemas(&self) -> impl Iterator<Item = (SchemaOf, &Path)> {
        let config = self.config.iter();
        let config = config.map(|config| (SchemaOf::Config, config.schema.as_path()));
        let components = self.components.iter().map(|(name, component)| {
            let of = SchemaOf::Component(name.clone());
            (of, component.schema.as_path())
        });
        config.chain(components)
    }

    fn validate(&self) -> Result<(), Error> {
        let name = &self.module.name;
        if !is_valid_name(name) {
            return Err(Error::Invalid(format!(
                "mod name `{name}` must only contain lowercase letters, digits, `_` and `-`, \
                 after a scope if it has one (`@scope/name`)"
            )));
        }
        for (name, component) in &self.components {
            check_bare_name("component", name, "")?;
            let owner = format!("component `{name}`");
            check_signals("signal", component.signals.keys(), &owner)?;
            check_signals("action", component.actions.keys(), &owner)?;
        }
        check_signals("action", self.actions.keys(), "a mod")?;
        if self.components.len() > MAX_COMPONENTS {
            return Err(Error::Invalid(format!(
                "a mod can have at most {MAX_COMPONENTS} components"
            )));
        }
        let entry = ("entry".to_owned(), self.module.entry.as_path());
        let schemas = self.schemas().map(|(of, path)| (of.to_string(), path));
        let files: Vec<_> = std::iter::once(entry).chain(schemas).collect();
        for (what, path) in &files {
            check_file(what, path)?;
        }
        check_apart(&files)?;
        let mut dependencies = self.dependencies.iter();
        if self.config.is_none()
            && let Some((name, _)) = dependencies.find(|(_, d)| !d.bind.is_empty())
        {
            return Err(Error::Invalid(format!(
                "`bind` of `{name}` is for items of the mod's own config, but it takes none: there is \
                 no [config]"
            )));
        }
        Ok(())
    }
}

/// Checks `name`, that of a `what`. `whose` comes after it in the error.
fn check_bare_name(what: &str, name: &str, whose: &str) -> Result<(), Error> {
    if is_valid_bare_name(name) {
        return Ok(());
    }
    Err(Error::Invalid(format!(
        "{what} name `{name}`{whose} must only contain lowercase letters, digits, `_` and `-`"
    )))
}

/// Checks `names`, those of the signals or actions, which `what` says, of `owner`.
fn check_signals<'a>(
    what: &str,
    names: impl ExactSizeIterator<Item = &'a String>,
    owner: &str,
) -> Result<(), Error> {
    if names.len() > MAX_SIGNALS {
        return Err(Error::Invalid(format!(
            "{owner} can have at most {MAX_SIGNALS} {what}s"
        )));
    }
    let whose = format!(" of {owner}");
    for name in names {
        check_bare_name(what, name, &whose)?;
    }
    Ok(())
}

/// Checks `path`, which the manifest names as the mod's `what`: a file of the mod besides
/// `rmod.toml`.
fn check_file(what: &str, path: &Path) -> Result<(), Error> {
    check_path(&path.to_string_lossy())
        .map_err(|reason| Error::Invalid(format!("{what} {path:?} {reason}")))?;
    let first = path.components().next().expect("it has components");
    if first.as_os_str().eq_ignore_ascii_case(MANIFEST_FILE_NAME) {
        return Err(Error::Invalid(format!(
            "{what} must not be `{MANIFEST_FILE_NAME}` itself"
        )));
    }
    Ok(())
}

/// Checks that `files`, what each is and its path, can all be files: that no two are one, and none would have to be
/// a directory too.
fn check_apart(files: &[(String, &Path)]) -> Result<(), Error> {
    // Without case, since some file systems do not tell names apart by it. Sorted, a path comes right before one
    // that is inside it, if there is any.
    let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let mut sorted: Vec<_> = files.iter().map(|(_, path)| lower(path)).zip(0..).collect();
    sorted.sort();
    for pair in sorted.windows(2) {
        let [(a, i), (b, j)] = pair else { continue };
        if b.starts_with(a) {
            let [(first, first_path), (second, second_path)] =
                [i.min(j), i.max(j)].map(|&at: &usize| &files[at]);
            return Err(Error::Invalid(format!(
                "{first} `{}` and {second} `{}` cannot both be files",
                first_path.display(),
                second_path.display()
            )));
        }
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
    use serde_json::{Value, json};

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
            manifest.dependencies["physics"].version,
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
            manifest.dependencies["@bob/ui"].version,
            VersionReq::parse(">=1, <3").unwrap()
        );

        for (dependencies, expected) in [
            ("a = \"@alice/ui@1\"\nb = \"@alice/ui@2\"", "more than once"),
            ("a = \"@alice/ui\"", "which versions"),
            ("a = \"new\"", "not a version requirement"),
            ("a = 1", "must be a string"),
            ("\"@alice/ui\" = \"1\"", "`ui = \"@alice/ui@1.2\"`"),
            ("\"../a\" = \"1\"", "must only contain"),
        ] {
            let error = parse(dependencies).unwrap_err().to_string();
            assert!(error.contains(expected), "{dependencies}: {error}");
        }
    }

    #[test]
    fn dependencies_can_be_given_a_config() {
        let parse = |dependency: &str| {
            format!(
                "{MINIMAL}\n[config]\nschema = \"a.json\"\n[dependencies.physics]\n{dependency}"
            )
            .parse::<Manifest>()
        };
        let manifest = parse(
            "package = \"@alice/physics\"\nversion = \"1.2\"\n\
             config = { steps = 2, layers.water.depth = 1.5, max = 1 }\n\
             [dependencies.physics.bind]\nmax = \"limits.speed\"\nlayers.water.on = true\n",
        )
        .unwrap();
        let physics = &manifest.dependencies["@alice/physics"];
        assert_eq!(physics.version, VersionReq::parse("1.2").unwrap());
        assert_eq!(
            Value::Object(physics.config.clone()),
            json!({ "steps": 2, "layers": { "water": { "depth": 1.5 } }, "max": 1 })
        );
        let bind = physics.bind.iter();
        let bind: Vec<_> = bind.map(|(to, from)| format!("{to} = {from}")).collect();
        assert_eq!(
            bind,
            ["layers.water.on = layers.water.on", "max = limits.speed"]
        );

        let physics = &parse("version = \"1\"").unwrap().dependencies["physics"];
        assert!(physics.is_config_empty());
        // What is below a bound item is used if that has no value.
        parse("version = \"1\"\nconfig.a.b = 1\nbind.a = true").unwrap();

        for (dependency, expected) in [
            ("", "needs a `version`"),
            ("version = 1", "`version` of `physics` must be a string"),
            (
                "version = \"1\"\npackage = \"@alice/a@1\"",
                "must be the name",
            ),
            ("version = \"1\"\npath = \"a\"", "unknown field `path`"),
            ("version = \"1\"\nbind = true", "must be a table"),
            ("version = \"1\"\nconfig.a = nan", "no such number"),
            ("version = \"1\"\nbind.a = \"a\"", "written `true`"),
            ("version = \"1\"\nbind.a.b = \"a.b\"", "written `true`"),
            ("version = \"1\"\nbind.a.b = false", "`a.b` must be `true`"),
            ("version = \"1\"\nbind.a = [\"b\"]", "`a` must be `true`"),
            (
                "version = \"1\"\nbind.a = \"b.\"",
                "not the name of an item",
            ),
            (
                "version = \"1\"\nconfig.a = 1\nbind.a.b = true",
                "`a` is no table",
            ),
        ] {
            let error = parse(dependency).unwrap_err().to_string();
            assert!(error.contains(expected), "{dependency}: {error}");
        }

        let own = "[dependencies.physics]\nversion = \"1\"\n";
        format!("{MINIMAL}\n{own}config.a = 1")
            .parse::<Manifest>()
            .unwrap();
        let error = format!("{MINIMAL}\n{own}bind.a = true")
            .parse::<Manifest>()
            .unwrap_err();
        assert!(error.to_string().contains("there is no [config]"));
    }

    #[test]
    fn components_are_named_with_a_schema() {
        let parse = |more: &str| format!("{MINIMAL}\n{more}").parse::<Manifest>();
        let manifest = parse(
            "[config]\nschema = \"a.json\"\n[components.enemy]\nschema = \"b/e.json\"\n\
             [components.a-b_1]\nschema = \"b/a.json\"",
        )
        .unwrap();
        let schemas: Vec<_> = manifest
            .schemas()
            .map(|(of, path)| (of.to_string(), path.to_str().unwrap()))
            .collect();
        let of = |name| format!("schema of component `{name}`");
        assert_eq!(
            schemas,
            [
                ("config schema".to_owned(), "a.json"),
                (of("a-b_1"), "b/a.json"),
                (of("enemy"), "b/e.json")
            ]
        );

        let component =
            |name: &str, path: &str| format!("[components.{name}]\nschema = \"{path}\"\n");
        let many = |n| (0..n).map(|i| component(&format!("c{i}"), &format!("{i}.json")));
        parse(&many(64).collect::<String>()).unwrap();
        for (more, expected) in [
            (component("Enemy", "a.json"), "component name `Enemy`"),
            (component("\"\"", "a.json"), "component name ``"),
            (component("a", "../a.json"), "schema of component `a`"),
            (component("a", "rmod.toml"), "must not be `rmod.toml`"),
            ("[components.a]".to_owned(), "missing field `schema`"),
            (many(65).collect(), "at most 64 components"),
            // Between the two in the order of text.
            (
                component("a", "s") + &component("b", "s.json") + &component("c", "S/a.json"),
                "schema of component `a` `s` and schema of component `c` `S/a.json` cannot both",
            ),
            (
                component("a", "minimal_mod.wasm"),
                "entry `minimal_mod.wasm` and schema of component `a`",
            ),
        ] {
            let error = parse(&more).unwrap_err().to_string();
            assert!(error.contains(expected), "{more}: {error}");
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
            "bin\\ui.wasm",
            "C:/ui.wasm",
            "bin//ui.wasm",
            "bin/./ui.wasm",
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
            ("../config.json", "relative path"),
            ("/config.json", "relative path"),
            ("", "relative path"),
            ("a\nb.json", "control characters"),
            ("rmod.toml", "itself"),
            ("Rmod.toml", "itself"),
            ("minimal_mod.wasm", "cannot both be files"),
            ("a\\b.json", "separated with"),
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

    #[test]
    fn components_have_signals_and_actions() {
        let parse = |more: &str| {
            let component = "[components.door]\nschema = \"door.json\"";
            format!("{MINIMAL}\n{component}\n{more}").parse::<Manifest>()
        };
        let manifest = parse(
            "signals.opened = {}\nactions.open.description = \"Opens it\"\n\
             [components.door.actions.a-b_1]\n",
        );
        let door = &manifest.unwrap().components["door"];
        assert_eq!(door.signals["opened"], SignalInfo::default());
        let names: Vec<_> = door.actions.keys().collect();
        assert_eq!(names, ["a-b_1", "open"]);
        let description = door.actions["open"].description.as_deref();
        assert_eq!(description, Some("Opens it"));
        assert!(parse("").unwrap().components["door"].signals.is_empty());

        let many = |n| -> String { (0..n).map(|i| format!("actions.a{i} = {{}}\n")).collect() };
        parse(&many(64)).unwrap();
        for (more, expected) in [
            (
                many(65).as_str(),
                "component `door` can have at most 64 actions",
            ),
            (
                "signals.Opened = {}",
                "signal name `Opened` of component `door`",
            ),
            (
                "actions.\"a.b\" = {}",
                "action name `a.b` of component `door`",
            ),
            ("signals = [\"opened\"]", "expected a map"),
            ("actions.open = { values = 1 }", "unknown field `values`"),
        ] {
            let error = parse(more).unwrap_err().to_string();
            assert!(error.contains(expected), "{more}: {error}");
        }
    }

    #[test]
    fn a_mod_has_actions_itself() {
        let parse = |more: &str| format!("{MINIMAL}\n{more}").parse::<Manifest>();
        let manifest = parse("[actions.add]\n[actions.reset]\ndescription = \"Back to 0\"\n");
        let actions = manifest.unwrap().actions;
        assert_eq!(actions["add"], ActionInfo::default());
        assert_eq!(actions["reset"].description.as_deref(), Some("Back to 0"));

        let many: String = (0..65).map(|i| format!("[actions.a{i}]\n")).collect();
        for (more, expected) in [
            (many.as_str(), "a mod can have at most 64 actions"),
            ("[actions.Add]", "action name `Add` of a mod"),
        ] {
            let error = parse(more).unwrap_err().to_string();
            assert!(error.contains(expected), "{error}");
        }
    }
}
