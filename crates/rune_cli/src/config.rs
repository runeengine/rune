//! The configs a project gives its mods, `config/<alias>.toml`, read and checked by the schemas of the
//! mods (see `docs/spec/rpak.md`).

use crate::failures::Failures;
use rmod::{About, ConfigError, ConfigSchema, Configs, Manifest, PassError, Writer};
use scribe::ResolvedMod;
use scribe::output::Failure;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// What a project is read for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Run,
    /// Its configs cannot name assets that are left out of the rpak.
    Pack,
}

/// What a mod that takes a config gets.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// The mod's own name, not its alias.
    pub name: String,
    pub value: Value,
}

/// The configs of a project in `project_dir` with `mods`, by the ids of the mods, which come with them: one
/// for each mod that takes a config, with what the project and other mods write in it. A file that is missing
/// counts as an empty one. There can be none for a mod that the project does not declare.
///
/// Fails if a file is for no such mod, if two write the same item, or if a config does not fit the schema of
/// its mod or names assets that are not there for `purpose`, and says all that is wrong with them, not only
/// the first.
pub fn read(
    project_dir: &Path,
    mods: &[(String, ResolvedMod)],
    purpose: Purpose,
) -> Result<BTreeMap<String, Config>, Failures> {
    read_all(project_dir, mods, purpose).map_err(Failures)
}

/// What is wrong, but not in a file of the project.
fn invalid(message: impl std::fmt::Display) -> Failure {
    Failure::new("invalid-config", message)
}

/// The configs of a project, put together but not checked by the schemas.
pub struct Composed {
    pub configs: Configs,
    /// Those of the mods, in their order.
    manifests: Vec<Manifest>,
    /// The files that the project has, by alias.
    files: BTreeMap<String, String>,
}

/// Puts together the configs of a project in `project_dir` with `mods`, or says all that keeps them from that.
pub fn compose(
    project_dir: &Path,
    mods: &[(String, ResolvedMod)],
) -> Result<Composed, Vec<Failure>> {
    let takes_config = mods
        .iter()
        .filter_map(|(_, module)| Some((module.alias.as_deref()?, module.config_schema.is_some())))
        .collect();
    let files = rpak::read_configs(project_dir, &takes_config).map_err(|e| vec![invalid(e)])?;
    let mut errors = Vec::new();
    let mut manifests = Vec::new();
    for (_, module) in mods {
        let manifest = rmod::Manifest::from_mod_dir(&module.dir)
            .map_err(|e| vec![Failure::new("invalid-mod", e)])?;
        let alias = module.alias.as_deref();
        let file = alias.and_then(|alias| Some((alias, files.get(alias)?)));
        let file = file.and_then(|(alias, text)| match rpak::config_to_json(text) {
            Ok(Value::Object(config)) => Some(config),
            Ok(_) => unreachable!("a TOML file is a table"),
            Err(e) => {
                let file = rpak::config_path(alias);
                errors.push(invalid(format!("{file}: {e}")).file(file));
                None
            }
        });
        manifests.push((manifest, file));
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let written = manifests
        .iter_mut()
        .map(|(manifest, file)| (&*manifest, file.take()));
    let configs = Configs::new(written).map_err(|errors| {
        let errors = errors.iter();
        errors
            .map(|e| describe_pass_error(e, mods))
            .collect::<Vec<_>>()
    })?;
    Ok(Composed {
        configs,
        manifests: manifests
            .into_iter()
            .map(|(manifest, _)| manifest)
            .collect(),
        files,
    })
}

fn read_all(
    project_dir: &Path,
    mods: &[(String, ResolvedMod)],
    purpose: Purpose,
) -> Result<BTreeMap<String, Config>, Vec<Failure>> {
    let Composed {
        configs,
        manifests,
        files,
    } = &compose(project_dir, mods)?;
    let has_values = |manifest: &Manifest| {
        let mut dependencies = manifest.dependencies.values();
        dependencies.any(|dependency| !dependency.config.is_empty())
    };
    let has_values = manifests.iter().any(has_values);
    let messages = Messages {
        configs,
        mods,
        files,
    };
    let mut errors = Vec::new();
    let assets = Arc::new(Assets::new(project_dir, purpose));
    let mut read = BTreeMap::new();
    for ((id, module), manifest) in mods.iter().zip(manifests) {
        let (Some(path), Some(value)) = (&module.config_schema, configs.get(&module.name)) else {
            continue;
        };
        let assets = Arc::clone(&assets);
        let check = move |kind: &str, path: &str| assets.check(kind, path);
        match check_one(path, manifest, value, check, has_values, &messages) {
            Ok(()) => {
                let name = module.name.clone();
                let value = value.clone();
                read.insert(id.clone(), Config { name, value });
            }
            Err(more) => errors.extend(more),
        }
    }
    if errors.is_empty() {
        Ok(read)
    } else {
        Err(errors)
    }
}

/// Why a mod cannot name an asset by itself.
const NO_ASSETS: &str =
    "a mod cannot name an asset, which are those of the project, but only pass one on";

/// Checks `value`, the config of the mod with `manifest`, by the schema in the file `path`. `has_values` says
/// whether any mod has values for others.
fn check_one(
    path: &Path,
    manifest: &Manifest,
    value: &Value,
    check_asset: impl Fn(&str, &str) -> Result<(), String> + Send + Sync + 'static,
    has_values: bool,
    messages: &Messages<'_>,
) -> Result<(), Vec<Failure>> {
    let invalid_mod = |message: String| vec![Failure::new("invalid-mod", message)];
    let text = std::fs::read_to_string(path)
        .map_err(|e| invalid_mod(format!("{}: {e}", path.display())))?;
    let invalid_schema = |e| invalid_mod(format!("invalid config schema {}: {e}", path.display()));
    let schema = ConfigSchema::parse(&text, rune_manifest::CONFIG_KEYWORDS, check_asset)
        .map_err(invalid_schema)?;
    schema.check_bound(manifest).map_err(invalid_schema)?;

    let name = &manifest.module.name;
    let project_only = schema.project_only();
    let mut errors: Vec<_> = messages
        .configs
        .check_project_only(name, &project_only)
        .iter()
        .map(invalid)
        .collect();
    let mut found = schema.validate(value).err().unwrap_or_default();
    if has_values {
        // Assets are what is refused only when all are.
        let refuse = |_: &str, _: &str| Err(NO_ASSETS.to_owned());
        let schema = ConfigSchema::parse(&text, rune_manifest::CONFIG_KEYWORDS, refuse)
            .map_err(invalid_schema)?;
        for mut error in schema.validate(value).err().unwrap_or_default() {
            let origin = messages.configs.origin(name, &error.path);
            if matches!(origin.writer, Some(Writer::Mod(_))) && !found.contains(&error) {
                // Whether there is a file of that name does not matter.
                found.retain(|other| other.path != error.path);
                NO_ASSETS.clone_into(&mut error.message);
                found.push(error);
            }
        }
    }
    for message in found
        .iter()
        .flat_map(|error| messages.describe(name, error))
    {
        // An error may be about several items that were written in one place.
        if !errors.contains(&message) {
            errors.push(message);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn describe_pass_error(error: &PassError, mods: &[(String, ResolvedMod)]) -> Failure {
    if let PassError::TwoWriters {
        name,
        item,
        writers: [Writer::Project, Writer::Mod(by)] | [Writer::Mod(by), Writer::Project],
    } = error
        && let Some(alias) = alias(mods, name)
    {
        let file = rpak::config_path(alias);
        return invalid(format!("{file}: `{item}` is already written by `{by}`")).file(file);
    }
    invalid(error)
}

/// What the project calls the mod `name`, if it declares it.
pub fn alias<'a>(mods: &'a [(String, ResolvedMod)], name: &str) -> Option<&'a str> {
    let (_, module) = mods.iter().find(|(_, module)| module.name == name)?;
    module.alias.as_deref()
}

/// Says what is wrong with configs so that whoever wrote it finds it, also where a mod passed it on.
struct Messages<'a> {
    configs: &'a Configs,
    mods: &'a [(String, ResolvedMod)],
    /// Those that the project has, by alias.
    files: &'a BTreeMap<String, String>,
}

impl Messages<'_> {
    /// What to say of `error`, in the config of the mod `name`: a message for each item that it is about.
    fn describe(&self, name: &str, error: &ConfigError) -> Vec<Failure> {
        let with = |field: &String| {
            let mut path = error.path.clone();
            path.push(field.clone());
            path
        };
        let paths = match &error.about {
            About::Value => vec![error.path.clone()],
            About::Missing(field) => vec![with(field)],
            About::Unexpected(fields) => fields.iter().map(with).collect(),
        };
        let paths = paths.iter();
        paths
            .map(|path| self.describe_at(name, error, path))
            .collect()
    }

    fn describe_at(&self, name: &str, error: &ConfigError, path: &[String]) -> Failure {
        let origin = self.configs.origin(name, path);
        let item = self.configs.show(&origin.name, &origin.path);
        let alias = alias(self.mods, &origin.name);
        let message = &error.message;
        let passed = if origin.through.is_empty() {
            String::new()
        } else {
            format!(
                ", for `{name}`, which gets it as `{}` through `{}`",
                self.configs.show(name, path),
                origin.through.join("`, `")
            )
        };
        let add = || {
            format!(
                "to write one, add the mod to [mods] in {}",
                rune_manifest::MANIFEST_FILE_NAME
            )
        };
        let file = alias.map(rpak::config_path);
        let message = match (&origin.writer, file.clone()) {
            (Some(Writer::Mod(by)), _) => {
                format!(
                    "`{by}` sets `{item}` of `{}`: {message}{passed}",
                    origin.name
                )
            }
            (Some(Writer::Project), Some(file)) if !passed.is_empty() => {
                format!("{file}: `{item}`: {message}{passed}")
            }
            (None, Some(file)) if !passed.is_empty() => {
                format!("{file}: `{item}` is missing: {message}{passed}")
            }
            (_, None) if !passed.is_empty() => format!(
                "`{}` needs `{item}` in its config: {message}{passed}; {}",
                origin.name,
                add()
            ),
            (_, Some(file)) if alias.is_some_and(|alias| self.files.contains_key(alias)) => {
                format!("{file}: {error}, for `{name}`")
            }
            (_, Some(file)) => format!("{file} is missing: {error}, for `{name}`"),
            (_, None) => format!(
                "`{name}`, which another mod depends on, needs a config: {error}; {}",
                add()
            ),
        };
        let failure = invalid(message);
        match file {
            // That is where to write it, but for what a mod wrote.
            Some(file) if !matches!(origin.writer, Some(Writer::Mod(_))) => failure.file(file),
            _ => failure,
        }
    }
}

/// The paths of the assets in an rpak of the project, and of the files that are left out of one.
type AssetPaths = (BTreeSet<String>, BTreeSet<String>);

/// The assets that configs and scenes can name.
pub struct Assets {
    project_dir: PathBuf,
    purpose: Purpose,
    /// Only looked for when a config names an asset.
    paths: OnceLock<Result<AssetPaths, String>>,
}

impl Assets {
    pub fn new(project_dir: &Path, purpose: Purpose) -> Self {
        Self {
            project_dir: project_dir.to_owned(),
            purpose,
            paths: OnceLock::new(),
        }
    }

    fn list(&self) -> Result<AssetPaths, String> {
        let (paths, excluded) = rpak::list_assets(&self.project_dir).map_err(|e| e.to_string())?;
        let excluded = excluded.into_iter().map(|file| file.path).collect();
        Ok((paths, excluded))
    }

    /// Checks that there is an asset `path` of `kind`, or says why not.
    pub fn check(&self, kind: &str, path: &str) -> Result<(), String> {
        rune_manifest::check_asset(kind, path)?;
        let (paths, excluded) = self.paths.get_or_init(|| self.list()).as_ref()?;
        let file = format!("{}/{path}", rpak::ASSETS_DIR);
        // An rpak that was unpacked has no `.rpakignore`, which may have taken a hidden file back.
        let is_excluded = excluded.contains(&file);
        if paths.contains(path) || (is_excluded && self.purpose == Purpose::Run) {
            Ok(())
        } else if is_excluded {
            Err(format!(
                "`{file}` is left out of rpaks, by {} or as a hidden file",
                rpak::IGNORE_FILE_NAME
            ))
        } else {
            Err(format!("there is no file `{file}`"))
        }
    }
}
