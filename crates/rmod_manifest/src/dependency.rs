//! `[dependencies]`: the mods that a mod needs, and what it writes in their configs.

use crate::item::{Item, table_to_json};
use crate::{ScopedRequirement, invalid_alias, is_valid_bare_name, is_valid_name};
use semver::VersionReq;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// A mod that another needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependency {
    /// The versions of it that will do.
    pub version: VersionReq,
    /// What the mod that needs it writes in its config, as JSON.
    pub config: Map<String, Value>,
    /// The items of its config that get what the mod that needs it has in its own: which item of that.
    pub bind: BTreeMap<Item, Item>,
}

impl Dependency {
    fn new(version: VersionReq) -> Self {
        Self {
            version,
            config: Map::new(),
            bind: BTreeMap::new(),
        }
    }

    /// Whether the mod that needs it writes nothing in its config.
    pub fn is_config_empty(&self) -> bool {
        self.config.is_empty() && self.bind.is_empty()
    }
}

/// Reads `[dependencies]`, whose keys are the aliases this mod gives the mods it depends on. The
/// aliases of others differ, so only the mods' own names are kept.
pub(crate) fn read_dependencies<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, Dependency>, D::Error> {
    let mut dependencies = BTreeMap::new();
    for (alias, written) in BTreeMap::<String, toml::Value>::deserialize(deserializer)? {
        if !is_valid_bare_name(&alias) {
            return Err(D::Error::custom(invalid_alias(&alias)));
        }
        let (name, dependency) = match written {
            toml::Value::String(requirement) => read_short(&alias, &requirement),
            toml::Value::Table(table) => read_table(&alias, table),
            _ => Err(format!(
                "`{alias}` must be a string, such as \"@scope/name@1.2\", or a table"
            )),
        }
        .map_err(D::Error::custom)?;
        if dependencies.contains_key(&name) {
            return Err(D::Error::custom(format!(
                "`{name}` is given more than once"
            )));
        }
        dependencies.insert(name, dependency);
    }
    Ok(dependencies)
}

fn read_short(alias: &str, requirement: &str) -> Result<(String, Dependency), String> {
    if requirement.starts_with('@') {
        let requirement: ScopedRequirement = requirement.parse()?;
        return Ok((requirement.name, Dependency::new(requirement.version)));
    }
    let version = read_version(alias, requirement)?;
    Ok((alias.to_owned(), Dependency::new(version)))
}

fn read_version(alias: &str, requirement: &str) -> Result<VersionReq, String> {
    VersionReq::parse(requirement)
        .map_err(|e| format!("`{requirement}`, for `{alias}`, is not a version requirement: {e}"))
}

fn read_table(alias: &str, table: toml::Table) -> Result<(String, Dependency), String> {
    let mut name = alias.to_owned();
    let mut version = None;
    let mut config = Map::new();
    let mut bind = BTreeMap::new();
    for (key, value) in table {
        match (key.as_str(), value) {
            ("package", toml::Value::String(package)) => {
                if !is_valid_name(&package) {
                    return Err(format!(
                        "`package` of `{alias}` must be the name of a mod, as in `@scope/name`, \
                         not `{package}`"
                    ));
                }
                name = package;
            }
            ("version", toml::Value::String(requirement)) => {
                version = Some(read_version(alias, &requirement)?);
            }
            ("config", toml::Value::Table(table)) => {
                config = table_to_json(table).map_err(|e| format!("`config` of `{alias}`: {e}"))?;
            }
            ("bind", toml::Value::Table(table)) => {
                read_bind(table, &mut Vec::new(), &mut bind)
                    .map_err(|e| format!("`bind` of `{alias}`: {e}"))?;
            }
            ("package" | "version", _) => {
                return Err(format!("`{key}` of `{alias}` must be a string"));
            }
            ("config" | "bind", _) => return Err(format!("`{key}` of `{alias}` must be a table")),
            _ => {
                return Err(format!(
                    "`{alias}` has an unknown field `{key}`, expected `package`, `version`, \
                     `config` or `bind`"
                ));
            }
        }
    }
    for item in bind.keys() {
        check_place(item, &config).map_err(|e| format!("`{alias}`: {e}"))?;
    }
    let version = version.ok_or_else(|| format!("`{alias}` needs a `version`"))?;
    let dependency = Dependency {
        version,
        config,
        bind,
    };
    Ok((name, dependency))
}

/// Reads `table`, the part of a `bind` table at `path`.
fn read_bind(
    table: toml::Table,
    path: &mut Vec<String>,
    bind: &mut BTreeMap<Item, Item>,
) -> Result<(), String> {
    for (key, value) in table {
        path.push(key);
        let item = || Item::new(path.clone());
        match value {
            toml::Value::Table(table) => read_bind(table, path, bind)?,
            toml::Value::Boolean(true) => {
                bind.insert(item(), item());
            }
            toml::Value::String(from) => {
                let item = item();
                let from: Item = from.parse().map_err(|e| format!("`{item}`: {e}"))?;
                if from == item {
                    return Err(format!(
                        "`{item}` is bound to the item of the same name, which is written `true`"
                    ));
                }
                bind.insert(item, from);
            }
            _ => {
                return Err(format!(
                    "`{}` must be `true`, for the item of the same name, or the name of another \
                     item in quotes",
                    item()
                ));
            }
        }
        path.pop();
    }
    Ok(())
}

/// Checks that `config` has tables on the way to `item`, which is bound.
fn check_place(item: &Item, config: &Map<String, Value>) -> Result<(), String> {
    let parts = item.parts();
    let mut table = config;
    for (index, part) in parts[..parts.len() - 1].iter().enumerate() {
        table = match table.get(part) {
            None => return Ok(()),
            Some(Value::Object(table)) => table,
            Some(_) => {
                return Err(format!(
                    "`bind` has `{item}`, but `{}` is no table in `config`",
                    Item::new(parts[..=index].to_vec())
                ));
            }
        };
    }
    Ok(())
}
