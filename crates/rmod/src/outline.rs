//! What a config can have by its schema, for people: to show it, or to write a file to start from.

use crate::{Keywords, project_only};
use serde_json::{Map, Value};

/// Limits, since schemas come from anyone and one with `$ref`s can describe far more than it is long.
const MAX_ITEMS: usize = 200;
const MAX_DEPTH: usize = 4;
/// Most `$ref`s that are followed from one schema to the next.
const MAX_REFS: usize = 8;
/// Most values or kinds that are named of those an item can have.
const MAX_CHOICES: usize = 16;
/// How deep choices can be in choices.
const MAX_CHOICE_DEPTH: usize = 3;

/// What a config can have, by [`outline`].
#[derive(Debug, Clone, PartialEq)]
pub struct Outline<'a> {
    /// By name, those that are required first.
    pub items: Vec<OutlineItem<'a>>,
    /// Whether some are left out, as there are too many or they are too deep.
    pub is_cut: bool,
}

/// An item that a config can have. All texts are the author's, and can have any characters.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem<'a> {
    pub name: &'a str,
    pub required: bool,
    /// Whether only the project decides it, with all in it.
    pub project_only: bool,
    pub title: Option<&'a str>,
    pub description: Option<&'a str>,
    /// What the author says that the mod uses without the item.
    pub default: Option<&'a Value>,
    /// What it can be, such as `number, 0 to 3` or `"a" or "b"`.
    pub kind: String,
    pub inside: Option<Inside<'a>>,
}

/// What is in an item that has items itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Inside<'a> {
    Table(Vec<OutlineItem<'a>>),
    /// Tables by names that whoever writes the config chooses, each with these items.
    Named(Vec<OutlineItem<'a>>),
    /// A list of tables, each with these items.
    List(Vec<OutlineItem<'a>>),
}

/// What a config by `schema`, which is one that can be published with `keywords`, can have.
///
/// This is only what simple schemas say. What depends on other values, such as `if`, is left out, so a
/// config made by it may still not be valid.
pub fn outline<'a>(schema: &'a Value, keywords: Keywords<'_>) -> Outline<'a> {
    let mut walk = Walk {
        root: schema,
        asset: keywords.asset.map(|asset| asset.name),
        left: MAX_ITEMS,
        is_cut: false,
    };
    let items = walk.items(&walk.view(schema), 0);
    Outline {
        items,
        is_cut: walk.is_cut,
    }
}

/// A schema with those that its `$ref`s lead to. The first that has a keyword counts.
struct View<'a>(Vec<&'a Map<String, Value>>);

impl<'a> View<'a> {
    fn get(&self, keyword: &str) -> Option<&'a Value> {
        self.0.iter().find_map(|schema| schema.get(keyword))
    }

    fn text(&self, keyword: &str) -> Option<&'a str> {
        self.get(keyword)?.as_str()
    }
}

struct Walk<'a, 'k> {
    root: &'a Value,
    asset: Option<&'k str>,
    /// How many items there can still be.
    left: usize,
    is_cut: bool,
}

impl<'a> Walk<'a, '_> {
    fn view(&self, schema: &'a Value) -> View<'a> {
        let mut schemas = Vec::new();
        let mut next = schema.as_object();
        while let Some(schema) = next
            && schemas.len() <= MAX_REFS
        {
            schemas.push(schema);
            let pointer = schema.get("$ref").and_then(Value::as_str);
            // One with escapes of URIs is of a name that hardly anyone uses, and is not followed.
            let pointer = pointer.and_then(|pointer| pointer.strip_prefix('#'));
            next = pointer
                .and_then(|pointer| self.root.pointer(pointer))
                .and_then(Value::as_object);
        }
        View(schemas)
    }

    /// The items of a table with the schema `table`, `depth` tables deep.
    fn items(&mut self, table: &View<'a>, depth: usize) -> Vec<OutlineItem<'a>> {
        let properties = table.get("properties").and_then(Value::as_object);
        let required = table.get("required").and_then(Value::as_array);
        let is_required = |name: &str| {
            required.is_some_and(|names| names.iter().any(|n| n.as_str() == Some(name)))
        };
        let mut properties: Vec<_> = properties
            .into_iter()
            .flatten()
            // `false` is for what must not be there.
            .filter(|(_, schema)| **schema != Value::Bool(false))
            .collect();
        properties.sort_by_key(|(name, _)| !is_required(name));

        let mut items = Vec::new();
        for (name, schema) in properties {
            if self.left == 0 || depth == MAX_DEPTH {
                self.is_cut = true;
                break;
            }
            self.left -= 1;
            let item = self.view(schema);
            items.push(OutlineItem {
                name,
                required: is_required(name),
                project_only: project_only::is_marked(schema),
                title: item.text("title"),
                description: item.text("description"),
                default: item.get("default").filter(|default| !default.is_null()),
                kind: self.kind(&item, 0),
                inside: self.inside(&item, depth + 1),
            });
        }
        items
    }

    fn inside(&mut self, item: &View<'a>, depth: usize) -> Option<Inside<'a>> {
        if item.get("properties").is_some() {
            return Some(Inside::Table(self.items(item, depth)));
        }
        let mut of = |keyword| {
            let each = self.view(item.get(keyword)?);
            each.get("properties")?;
            Some(self.items(&each, depth))
        };
        if let Some(items) = of("additionalProperties") {
            return Some(Inside::Named(items));
        }
        of("items").map(Inside::List)
    }

    /// What a value can be, `depth` choices deep.
    fn kind(&self, item: &View<'a>, depth: usize) -> String {
        const ANY: &str = "any value";
        if let Some(value) = item.get("const") {
            return value.to_string();
        }
        if let Some(values) = item.get("enum").and_then(Value::as_array) {
            // TOML has no `null`.
            let values = values.iter().filter(|value| !value.is_null());
            return choices(values.map(Value::to_string));
        }
        for keyword in ["anyOf", "oneOf"] {
            if let Some(schemas) = item.get(keyword).and_then(Value::as_array) {
                if depth == MAX_CHOICE_DEPTH {
                    return ANY.to_owned();
                }
                let views = schemas.iter().map(|schema| self.view(schema));
                let views = views.filter(|v| v.text("type") != Some("null"));
                return choices(views.map(|view| self.kind(&view, depth + 1)));
            }
        }
        let types = match item.get("type") {
            Some(Value::String(one)) => vec![one.as_str()],
            Some(Value::Array(types)) => types.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        let types = types.into_iter().filter(|name| *name != "null");
        let kinds: Vec<_> = types
            .map(|name| self.kind_of_type(name, item, depth))
            .collect();
        if kinds.is_empty() {
            let is_table = item.get("properties").is_some();
            if is_table { "table" } else { ANY }.to_owned()
        } else {
            choices(kinds.into_iter())
        }
    }

    fn kind_of_type(&self, name: &str, item: &View<'a>, depth: usize) -> String {
        match name {
            "string" => match self.asset.and_then(|asset| item.text(asset)) {
                Some(kind) => format!("path of an asset ({kind})"),
                None => name.to_owned(),
            },
            "number" | "integer" => {
                let limit = |keyword| item.get(keyword).filter(|limit| limit.is_number());
                let name = if name == "integer" {
                    "whole number"
                } else {
                    name
                };
                let mut kind = match (limit("minimum"), limit("maximum")) {
                    (Some(min), Some(max)) => format!("{name}, {min} to {max}"),
                    (Some(min), None) => format!("{name}, at least {min}"),
                    (None, Some(max)) => format!("{name}, at most {max}"),
                    (None, None) => name.to_owned(),
                };
                if let Some(min) = limit("exclusiveMinimum") {
                    kind += &format!(", more than {min}");
                }
                if let Some(max) = limit("exclusiveMaximum") {
                    kind += &format!(", less than {max}");
                }
                kind
            }
            "boolean" => "true or false".to_owned(),
            "array" => match item.get("items") {
                Some(each) if depth < MAX_CHOICE_DEPTH => {
                    format!("list, each: {}", self.kind(&self.view(each), depth + 1))
                }
                _ => "list".to_owned(),
            },
            // The only one left.
            _ => "table".to_owned(),
        }
    }
}

/// `kinds` in words, without those that are there twice.
fn choices(kinds: impl Iterator<Item = String>) -> String {
    let mut named: Vec<String> = Vec::new();
    for kind in kinds {
        if named.contains(&kind) {
            continue;
        }
        if named.len() == MAX_CHOICES {
            named.push("others".to_owned());
            break;
        }
        named.push(kind);
    }
    named.join(" or ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AssetKeyword;
    use serde_json::json;

    const KEYWORDS: Keywords<'_> = Keywords {
        reserved: &[],
        asset: Some(AssetKeyword {
            name: "x-engine-asset",
            kinds: &["image"],
        }),
    };

    fn kind(schema: &Value) -> String {
        let schema =
            json!({ "properties": { "a": schema }, "$defs": { "n": { "type": "number" } } });
        outline(&schema, KEYWORDS).items[0].kind.clone()
    }

    #[test]
    fn kinds_are_in_words() {
        for (schema, words) in [
            (json!(true), "any value"),
            (json!({ "type": "boolean" }), "true or false"),
            (
                json!({ "type": "number", "minimum": -3, "maximum": 3 }),
                "number, -3 to 3",
            ),
            (
                json!({ "type": "integer", "minimum": 0 }),
                "whole number, at least 0",
            ),
            (
                json!({ "type": "number", "exclusiveMaximum": 1 }),
                "number, less than 1",
            ),
            (json!({ "enum": ["a", "b", null] }), "\"a\" or \"b\""),
            (
                json!({ "oneOf": [{ "const": "a" }, { "enum": ["b"] }, { "type": "null" }] }),
                "\"a\" or \"b\"",
            ),
            (
                json!({ "type": ["string", "null"], "x-engine-asset": "image" }),
                "path of an asset (image)",
            ),
            (
                json!({ "type": "array", "items": { "$ref": "#/$defs/n" } }),
                "list, each: number",
            ),
        ] {
            assert_eq!(kind(&schema), words, "{schema}");
        }
    }

    #[test]
    fn items_can_have_items() {
        let schema = json!({
            "properties": {
                "area": { "type": "object", "properties": { "size": { "type": "number" } } },
                "enemies": { "type": "array", "items": { "$ref": "#/$defs/enemy" } },
                "gone": false,
                "layers": { "type": "object", "additionalProperties": { "$ref": "#/$defs/enemy" } },
                "speed": { "$ref": "#/$defs/speed", "default": 2 },
            },
            "required": ["speed"],
            "$defs": {
                "enemy": { "type": "object", "properties": { "health": { "type": "integer" } } },
                "speed": { "type": "number", "description": "How fast", "default": 1 },
            },
        });
        let outline = outline(&schema, KEYWORDS);
        assert!(!outline.is_cut);
        let [speed, area, enemies, layers] = &outline.items[..] else {
            panic!("{outline:?}");
        };
        assert!(speed.required && speed.name == "speed");
        // What is next to a `$ref` comes before what it leads to.
        assert_eq!(speed.default, Some(&json!(2)));
        assert_eq!(speed.description, Some("How fast"));
        assert!(matches!(&area.inside, Some(Inside::Table(items)) if items[0].name == "size"));
        assert!(matches!(&enemies.inside, Some(Inside::List(items)) if items[0].name == "health"));
        assert!(matches!(&layers.inside, Some(Inside::Named(items)) if items[0].name == "health"));
    }

    #[test]
    fn what_refers_to_itself_ends() {
        let schema = json!({
            "$ref": "#/$defs/a",
            "$defs": {
                "a": { "properties": {
                    "x": { "$ref": "#/$defs/a" }, "y": { "$ref": "#/$defs/a" }, "z": { "$ref": "#/$defs/b" },
                } },
                "b": { "anyOf": [{ "$ref": "#/$defs/b" }, { "$ref": "#/$defs/c" }] },
                "c": { "$ref": "#/$defs/c" },
            },
        });
        let outline = outline(&schema, KEYWORDS);
        assert!(outline.is_cut);
        assert_eq!(outline.items.len(), 3);
    }
}
