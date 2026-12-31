//! The configs a project gives its mods, `config/<alias>.toml`, read and checked by the schemas of the
//! mods (see `spec/rpak.md`).

use rmod::ConfigSchema;
use scribe::ResolvedMod;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// What a mod that takes a config gets.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// The mod's own name, not its alias.
    pub name: String,
    pub value: Value,
}

/// The configs in `project_dir`, of a project with `mods`, by the aliases of the mods: one for each
/// mod that takes a config. A file that is missing counts as an empty one.
///
/// Fails if a file is for no such mod, or if a config does not fit the schema of its mod, and says all
/// that is wrong with them, not only the first.
pub fn read(project_dir: &Path, mods: &[ResolvedMod]) -> Result<BTreeMap<String, Config>, String> {
    let takes_config = mods
        .iter()
        .map(|module| (module.alias.as_str(), module.config_schema.is_some()))
        .collect();
    let files = rpak::read_configs(project_dir, &takes_config).map_err(|e| e.to_string())?;
    let mut configs = BTreeMap::new();
    let mut errors = Vec::new();
    for module in mods {
        let Some(schema) = &module.config_schema else {
            continue;
        };
        let schema = std::fs::read_to_string(schema)
            .map_err(|e| format!("{}: {e}", schema.display()))
            .and_then(|text| {
                ConfigSchema::parse(&text, rune_manifest::RESERVED_KEYWORDS)
                    .map_err(|e| format!("invalid config schema {}: {e}", schema.display()))
            });
        let file = files.get(&module.alias);
        let config = schema.map_err(|e| vec![e]).and_then(|schema| {
            read_one(
                &module.alias,
                &module.name,
                file.map(String::as_str),
                &schema,
            )
        });
        match config {
            Ok(value) => {
                let name = module.name.clone();
                configs.insert(module.alias.clone(), Config { name, value });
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

/// What the mod `name`, which the project calls `alias`, gets of `config`, the contents of its file.
fn read_one(
    alias: &str,
    name: &str,
    config: Option<&str>,
    schema: &ConfigSchema,
) -> Result<Value, Vec<String>> {
    let path = rpak::config_path(alias);
    let value = rpak::config_to_json(config.unwrap_or_default())
        .map_err(|e| vec![format!("{path}: {e}")])?;
    let missing = if config.is_none() { " is missing" } else { "" };
    schema.validate(&value).map_err(|errors| {
        errors
            .iter()
            .map(|e| format!("{path}{missing}: {e}, for `{name}`"))
            .collect::<Vec<_>>()
    })?;
    Ok(value)
}
