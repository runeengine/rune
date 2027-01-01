//! Putting the schema of a mod in a larger one, such as that of a file with what several mods define.

use crate::config_schema::{SCHEMA, SCHEMA_LIST, SCHEMA_MAP, escape, fragment};
use serde_json::{Map, Value};

/// `schema`, one that [can be published](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#config-schemas),
/// as it has to be in another schema of the same draft at `path`, the keys that lead there. References in it lead to
/// the same as before.
pub fn embed(schema: &Value, path: &[&str]) -> Value {
    let place = Place {
        pointer: path.iter().map(|key| format!("/{}", escape(key))).collect(),
        path,
    };
    let mut schema = place.schema(schema);
    if let Value::Object(top) = &mut schema {
        // They are for a whole file, and `$id` would change what `#` means.
        top.remove("$schema");
        top.remove("$id");
    }
    schema
}

struct Place<'a> {
    pointer: String,
    path: &'a [&'a str],
}

impl Place<'_> {
    fn schema(&self, schema: &Value) -> Value {
        let Value::Object(schema) = schema else {
            return schema.clone();
        };
        let keywords = schema.iter().map(|(keyword, value)| {
            let value = match (keyword.as_str(), value) {
                ("$ref" | "$dynamicRef", Value::String(reference)) => self.reference(reference),
                ("$anchor" | "$dynamicAnchor", Value::String(name)) => self.anchor(name).into(),
                (name, _) if SCHEMA.contains(&name) => self.schema(value),
                (name, Value::Array(list)) if SCHEMA_LIST.contains(&name) => {
                    list.iter().map(|schema| self.schema(schema)).collect()
                }
                (name, Value::Object(map)) if SCHEMA_MAP.contains(&name) => map
                    .iter()
                    .map(|(name, schema)| (name.clone(), self.schema(schema)))
                    .collect::<Map<_, _>>()
                    .into(),
                _ => value.clone(),
            };
            (keyword.clone(), value)
        });
        keywords.collect::<Map<_, _>>().into()
    }

    /// `reference`, which starts with `#`: a JSON pointer or the name of an anchor follows, or nothing.
    fn reference(&self, reference: &str) -> Value {
        let to = reference.strip_prefix('#').unwrap_or(reference);
        if to.is_empty() || to.starts_with('/') {
            format!("#{}{to}", fragment(&self.pointer)).into()
        } else {
            format!("#{}", self.anchor(to)).into()
        }
    }

    /// Anchors are for a whole file, so those of two schemas must not be the same.
    fn anchor(&self, name: &str) -> String {
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let path = self
            .path
            .join(".")
            .replace(|c| !allowed(c) && c != '.', "_");
        format!("_{path}.{name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn references_lead_to_the_same_as_before() {
        let schema = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "$id": "https://example.com/a.json",
            "type": "object",
            "properties": {
                "$ref": { "$ref": "#/$defs/a%20b" },
                "parts": { "items": { "$ref": "#" }, "default": [{ "$ref": "#" }] },
                "size": { "anyOf": [{ "$ref": "#size" }, { "const": { "$ref": "#/a" } }] },
            },
            "additionalProperties": false,
            "$defs": { "a b": { "type": "string" }, "size": { "$anchor": "size", "maximum": 3 } },
        });
        let embedded = embed(&schema, &["properties", "x/y"]);
        assert_eq!(
            embedded,
            json!({
                "type": "object",
                "properties": {
                    "$ref": { "$ref": "#/properties/x~1y/$defs/a%20b" },
                    "parts": { "items": { "$ref": "#/properties/x~1y" }, "default": [{ "$ref": "#" }] },
                    "size": { "anyOf": [
                        { "$ref": "#_properties.x_y.size" },
                        { "const": { "$ref": "#/a" } },
                    ] },
                },
                "additionalProperties": false,
                "$defs": {
                    "a b": { "type": "string" },
                    "size": { "$anchor": "_properties.x_y.size", "maximum": 3 },
                },
            })
        );

        let whole =
            json!({ "properties": { "x/y": embedded, "z": embed(&schema, &["properties", "z"]) } });
        let validator = jsonschema::draft202012::new(&whole).unwrap();
        for (value, is_valid) in [
            (
                json!({ "$ref": "a", "size": 2, "parts": [{ "size": 3 }] }),
                true,
            ),
            (json!({ "$ref": 1 }), false),
            (json!({ "size": 4 }), false),
            (json!({ "parts": [{ "other": 1 }] }), false),
        ] {
            for key in ["x/y", "z"] {
                assert_eq!(
                    validator.is_valid(&json!({ key: value })),
                    is_valid,
                    "{key}: {value}"
                );
            }
        }
    }
}
