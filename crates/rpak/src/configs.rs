//! Finding the configs that a project gives its mods: `config/<alias>.toml`.

use crate::Error;
use serde_json::Value;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// Directory of a project, and of an archive, that holds the configs of its mods.
pub const CONFIG_DIR: &str = "config";

/// Ending of the files in [`CONFIG_DIR`].
const EXTENSION: &str = ".toml";

/// Whether what is called `name` was left in a directory by a system or an editor.
fn is_left_behind(name: &str) -> bool {
    name.starts_with('.') || name == "Thumbs.db" || name == "desktop.ini"
}

/// The configs in the project directory `dir`, by the aliases of the mods they are for: the
/// contents of the files, which are not looked into. `mods` has the aliases of the project's mods,
/// and whether each takes a config.
///
/// Anything in the directory that is not a config of one of them is an error, since most likely
/// its name is mistyped. Only hidden files, `Thumbs.db` and `desktop.ini` are passed over.
pub fn read_configs(
    dir: impl AsRef<Path>,
    mods: &BTreeMap<&str, bool>,
) -> Result<BTreeMap<String, String>, Error> {
    let dir = dir.as_ref().join(CONFIG_DIR);
    let error = |path: &Path, source| Error::Io {
        path: path.to_owned(),
        source,
    };
    let mut configs = BTreeMap::new();
    let entries = match std::fs::read_dir(&dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(configs),
        entries => entries.map_err(|e| error(&dir, e))?,
    };
    let mut paths = Vec::new();
    for entry in entries {
        paths.push(entry.map_err(|e| error(&dir, e))?.path());
    }
    // The same error each time, if there are several.
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if is_left_behind(&name) {
            continue;
        }
        let alias = alias(&name)?;
        check_alias(alias, mods.get(alias).copied())?;
        let config = std::fs::read_to_string(&path).map_err(|e| error(&path, e))?;
        configs.insert(alias.to_owned(), config);
    }
    Ok(configs)
}

/// The path of the config for the mod `alias`, in a project directory or an archive.
pub fn config_path(alias: &str) -> String {
    format!("{CONFIG_DIR}/{alias}{EXTENSION}")
}

/// The alias of the mod that the file `name` in [`CONFIG_DIR`] is for.
pub(crate) fn alias(name: &str) -> Result<&str, Error> {
    name.strip_suffix(EXTENSION).ok_or_else(|| {
        Error::Config(format!(
            "`{CONFIG_DIR}/{}` is not named `<alias of a mod>{EXTENSION}`",
            name.escape_debug()
        ))
    })
}

/// Checks that a project can have a config for `alias`. `takes_config` says whether that mod takes
/// one, if there is such a mod.
pub(crate) fn check_alias(alias: &str, takes_config: Option<bool>) -> Result<(), Error> {
    let reason = match takes_config {
        Some(true) => return Ok(()),
        Some(false) => "takes no config",
        None => "is not in [mods]",
    };
    let alias = alias.escape_debug();
    Err(Error::Config(format!(
        "{CONFIG_DIR}/{alias}{EXTENSION}: the mod `{alias}` {reason}"
    )))
}

/// The JSON that a mod gets of `config`, the contents of its file, which are TOML. An empty one is an
/// empty object, as is that of a project that has no file for the mod.
pub fn config_to_json(config: &str) -> Result<Value, String> {
    let table: toml::Table = config.parse().map_err(|e: toml::de::Error| e.to_string())?;
    value(toml::Value::Table(table))
}

/// `toml` in JSON: dates and times are strings.
fn value(toml: toml::Value) -> Result<Value, String> {
    Ok(match toml {
        toml::Value::String(text) => text.into(),
        toml::Value::Integer(number) => number.into(),
        toml::Value::Float(number) => serde_json::Number::from_f64(number)
            .ok_or_else(|| {
                format!("`{number}` cannot be given to mods, as JSON has no such number")
            })?
            .into(),
        toml::Value::Boolean(is) => is.into(),
        toml::Value::Datetime(time) => time.to_string().into(),
        toml::Value::Array(items) => {
            Value::Array(items.into_iter().map(value).collect::<Result<_, _>>()?)
        }
        toml::Value::Table(table) => Value::Object(
            table
                .into_iter()
                .map(|(key, item)| Ok((key, value(item)?)))
                .collect::<Result<_, String>>()?,
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn toml_becomes_json() {
        let toml = "a = 1\nb = 1.5\nc = [true, 'x']\nd = 2026-12-31\n[e.f]\ng = 'h'\n";
        let expected = json!({
            "a": 1, "b": 1.5, "c": [true, "x"], "d": "2026-12-31", "e": { "f": { "g": "h" } }
        });
        assert_eq!(config_to_json(toml).unwrap(), expected);
        assert_eq!(config_to_json("").unwrap(), json!({}));
        for number in ["nan", "inf", "-inf"] {
            let error = config_to_json(&format!("a = [{number}]")).unwrap_err();
            assert!(error.contains("no such number"), "{error}");
        }
        config_to_json("a = ").unwrap_err();
    }
}
