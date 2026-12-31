//! The configs a project gives its mods, `config/<alias>.toml`, checked by the schemas of the mods
//! (see `docs/design/mod-config.md`).

use rmod::ConfigSchema;
use scribe::ResolvedMod;
use serde_json::Value;
use std::path::Path;

/// Checks the configs in `project_dir`, of a project with `mods`: that each file is for a mod that
/// takes a config, and that every such mod gets one that fits its schema. A file that is missing
/// counts as an empty one. Says all that is wrong with them, not only the first.
pub fn check(project_dir: &Path, mods: &[ResolvedMod]) -> Result<(), String> {
    let takes_config = mods
        .iter()
        .map(|module| (module.alias.as_str(), module.config_schema.is_some()))
        .collect();
    let configs = rpak::read_configs(project_dir, &takes_config).map_err(|e| e.to_string())?;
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
        let config = configs.get(&module.alias);
        let checked = schema.map_err(|e| vec![e]).and_then(|schema| {
            check_one(
                &module.alias,
                &module.name,
                config.map(String::as_str),
                &schema,
            )
        });
        if let Err(more) = checked {
            errors.extend(more);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        // They quote files that may come from an rpak, which are not to be read as commands by a
        // terminal.
        let is_control = |c: char| c.is_control() && c != '\n';
        Err(errors.join("\n").replace(is_control, "?"))
    }
}

/// Checks `config`, the contents of the file for the mod `name` that the project calls `alias`.
fn check_one(
    alias: &str,
    name: &str,
    config: Option<&str>,
    schema: &ConfigSchema,
) -> Result<(), Vec<String>> {
    let path = rpak::config_path(alias);
    let value = to_json(config.unwrap_or_default()).map_err(|e| vec![format!("{path}: {e}")])?;
    let missing = if config.is_none() { " is missing" } else { "" };
    schema.validate(&value).map_err(|errors| {
        errors
            .iter()
            .map(|e| format!("{path}{missing}: {e}, for `{name}`"))
            .collect()
    })
}

/// The JSON that a mod gets of `config`, which is TOML.
fn to_json(config: &str) -> Result<Value, String> {
    let table: toml::Table = config.parse().map_err(|e| format!("{e}"))?;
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
        assert_eq!(to_json(toml).unwrap(), expected);
        assert_eq!(to_json("").unwrap(), json!({}));
        for number in ["nan", "inf", "-inf"] {
            let error = to_json(&format!("a = [{number}]")).unwrap_err();
            assert!(error.contains("no such number"), "{error}");
        }
        to_json("a = ").unwrap_err();
    }
}
