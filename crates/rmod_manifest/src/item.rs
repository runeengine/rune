//! The items of configs, and the JSON that a mod gets of what is written in TOML.

use serde_json::{Map, Value};
use std::fmt;
use std::str::FromStr;

/// The place of an item in a config: the keys that lead to it, of which there is at least one. It is written as
/// a key is in TOML, such as `layers.water.depth`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Item(Vec<String>);

impl Item {
    /// The item that the keys `parts` lead to.
    ///
    /// # Panics
    ///
    /// If there are none.
    pub fn new(parts: Vec<String>) -> Self {
        assert!(!parts.is_empty(), "an item has a key");
        Self(parts)
    }

    /// The keys that lead to it.
    pub fn parts(&self) -> &[String] {
        &self.0
    }
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, part) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(".")?;
            }
            f.write_str(&item_key(part))?;
        }
        Ok(())
    }
}

impl FromStr for Item {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let keys = toml_edit::Key::parse(s)
            .map_err(|_| format!("{s:?} is not the name of an item, as in \"layers.water\""))?;
        Ok(Self::new(
            keys.iter().map(|key| key.get().to_owned()).collect(),
        ))
    }
}

/// `key` as it is written in TOML: in quotes if it has to be.
pub fn item_key(key: &str) -> String {
    let is_bare = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if !key.is_empty() && key.chars().all(is_bare) {
        key.to_owned()
    } else {
        format!("{key:?}")
    }
}

/// The JSON of `config`, a config written in TOML. An empty one is an empty object.
pub fn config_to_json(config: &str) -> Result<Value, String> {
    let table: toml::Table = config.parse().map_err(|e: toml::de::Error| e.to_string())?;
    table_to_json(table).map(Value::Object)
}

pub(crate) fn table_to_json(table: toml::Table) -> Result<Map<String, Value>, String> {
    table
        .into_iter()
        .map(|(key, item)| Ok((key, to_json(item)?)))
        .collect()
}

/// `toml` in JSON: dates and times are strings.
fn to_json(toml: toml::Value) -> Result<Value, String> {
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
            Value::Array(items.into_iter().map(to_json).collect::<Result<_, _>>()?)
        }
        toml::Value::Table(table) => Value::Object(table_to_json(table)?),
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

    #[test]
    fn items_are_written_as_keys() {
        for (text, parts, shown) in [
            ("a", &["a"][..], "a"),
            ("a . b-c", &["a", "b-c"], "a.b-c"),
            ("a.\"b c\".'d.e'", &["a", "b c", "d.e"], "a.\"b c\".\"d.e\""),
        ] {
            let item: Item = text.parse().unwrap();
            assert_eq!(item.parts(), parts);
            assert_eq!(item.to_string(), shown);
            assert_eq!(shown.parse::<Item>().unwrap(), item);
        }
        for text in ["", "a.", ".a", "a b", "a = 1", "[a]"] {
            assert!(text.parse::<Item>().is_err(), "{text}");
        }
    }
}
