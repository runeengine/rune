//! The configs a project gives its mods, `config/<alias>.toml`, read and checked by the schemas of the
//! mods (see `spec/rpak.md`).

use rmod::ConfigSchema;
use scribe::ResolvedMod;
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

/// The configs in `project_dir`, of a project with `mods`, by the ids of the mods, which come with them: one
/// for each mod that takes a config. A file that is missing counts as an empty one. There can be none for a
/// mod that the project does not declare.
///
/// Fails if a file is for no such mod, or if a config does not fit the schema of its mod or names assets
/// that are not there for `purpose`, and says all that is wrong with them, not only the first.
pub fn read(
    project_dir: &Path,
    mods: &[(String, ResolvedMod)],
    purpose: Purpose,
) -> Result<BTreeMap<String, Config>, String> {
    let takes_config = mods
        .iter()
        .filter_map(|(_, module)| Some((module.alias.as_deref()?, module.config_schema.is_some())))
        .collect();
    let files = rpak::read_configs(project_dir, &takes_config).map_err(|e| e.to_string())?;
    let assets = Arc::new(Assets::new(project_dir, purpose));
    let mut configs = BTreeMap::new();
    let mut errors = Vec::new();
    for (id, module) in mods {
        let Some(schema) = &module.config_schema else {
            continue;
        };
        let schema = std::fs::read_to_string(schema)
            .map_err(|e| format!("{}: {e}", schema.display()))
            .and_then(|text| {
                let assets = Arc::clone(&assets);
                let check = move |kind: &str, path: &str| assets.check(kind, path);
                ConfigSchema::parse(&text, rune_manifest::CONFIG_KEYWORDS, check)
                    .map_err(|e| format!("invalid config schema {}: {e}", schema.display()))
            });
        let alias = module.alias.as_deref();
        let file = alias.and_then(|alias| files.get(alias));
        let config = schema
            .map_err(|e| vec![e])
            .and_then(|schema| read_one(alias, &module.name, file.map(String::as_str), &schema));
        match config {
            Ok(value) => {
                let name = module.name.clone();
                configs.insert(id.clone(), Config { name, value });
            }
            Err(more) => errors.extend(more),
        }
    }
    if errors.is_empty() {
        Ok(configs)
    } else {
        // They quote files that may come from an rpak, which are not to be read as commands by a
        // terminal.
        let is_control = |c: char| c.is_control() && c != '\n';
        Err(errors.join("\n").replace(is_control, "?"))
    }
}

/// What the mod `name`, which the project calls `alias` if it declares it, gets of `config`, the contents of
/// its file.
fn read_one(
    alias: Option<&str>,
    name: &str,
    config: Option<&str>,
    schema: &ConfigSchema,
) -> Result<Value, Vec<String>> {
    let path = alias.map(rpak::config_path);
    let value = rpak::config_to_json(config.unwrap_or_default())
        .map_err(|e| vec![format!("{}: {e}", path.as_deref().unwrap_or(name))])?;
    schema.validate(&value).map_err(|errors| {
        errors
            .iter()
            .map(|e| match (&path, config) {
                (Some(path), Some(_)) => format!("{path}: {e}, for `{name}`"),
                (Some(path), None) => format!("{path} is missing: {e}, for `{name}`"),
                (None, _) => format!(
                    "`{name}`, which another mod depends on, needs a config: {e}; to write one, \
                     add the mod to [mods] in {}",
                    rune_manifest::MANIFEST_FILE_NAME
                ),
            })
            .collect::<Vec<_>>()
    })?;
    Ok(value)
}

/// The paths of the assets in an rpak of the project, and of the files that are left out of one.
type AssetPaths = (BTreeSet<String>, BTreeSet<String>);

/// The assets that configs can name.
struct Assets {
    project_dir: PathBuf,
    purpose: Purpose,
    /// Only looked for when a config names an asset.
    paths: OnceLock<Result<AssetPaths, String>>,
}

impl Assets {
    fn new(project_dir: &Path, purpose: Purpose) -> Self {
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
    fn check(&self, kind: &str, path: &str) -> Result<(), String> {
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
