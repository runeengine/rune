//! The keyword that says that only the project decides an item of a config (see `docs/spec/rmod.md`).
//!
//! It can only be where it is certain which item it is about: next to what `properties` says of one, from the top
//! of the schema on. So the items are known without a config.

use crate::Item;
use serde_json::Value;

/// What the keywords start with that the format of rmods has itself.
pub(crate) const RESERVED: &str = "x-rmod-";
pub(crate) const KEYWORD: &str = "x-rmod-project-only";

/// Checks the keyword with `value` in a schema at the JSON pointer `path`.
pub(crate) fn check(value: &Value, path: &str) -> Result<(), String> {
    if *value != Value::Bool(true) {
        return Err(format!("`{KEYWORD}` can only be `true`"));
    }
    let parts: Vec<_> = path.split('/').skip(1).collect();
    let is_item = |pair: &[&str]| pair.len() == 2 && pair[0] == "properties";
    if parts.is_empty() || !parts.chunks(2).all(is_item) {
        return Err(format!(
            "`{KEYWORD}` can only be at an item that `properties` leads to from the top on, not in \
             a definition, a list or a choice; at a table, it is for all in it"
        ));
    }
    Ok(())
}

/// Whether `reference`, a `$ref`, cannot lead to a schema with the keyword in it. It is not said for which item it
/// would be there.
pub(crate) fn is_apart(reference: &str) -> bool {
    reference.starts_with("#/$defs/")
}

/// Whether the item with `schema` has the keyword.
pub(crate) fn is_marked(schema: &Value) -> bool {
    schema.get(KEYWORD).is_some()
}

/// The items with the keyword in `schema`, one that can be published. It holds for all in them too.
pub(crate) fn items(schema: &Value) -> Vec<Item> {
    let mut items = Vec::new();
    add(schema, &mut Vec::new(), &mut items);
    // Whether `properties` keeps its order depends on the features `serde_json` is built with.
    items.sort_by_cached_key(Item::to_string);
    items
}

fn add(schema: &Value, path: &mut Vec<String>, items: &mut Vec<Item>) {
    let properties = schema.get("properties").and_then(Value::as_object);
    for (name, schema) in properties.into_iter().flatten() {
        path.push(name.clone());
        if is_marked(schema) {
            items.push(Item::new(path.clone()));
        } else {
            add(schema, path, items);
        }
        path.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Keywords, check_config_schema};
    use serde_json::json;

    fn check(extra: &Value) -> Result<Vec<String>, String> {
        let mut schema = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema", "type": "object"
        });
        let fields = extra.as_object().unwrap().clone();
        schema.as_object_mut().unwrap().extend(fields);
        let schema = check_config_schema(&schema.to_string(), Keywords::default())?;
        Ok(items(&schema).iter().map(ToString::to_string).collect())
    }

    #[test]
    fn items_are_found_where_it_is_certain() {
        let marked = json!({ "$ref": "#/$defs/url", KEYWORD: true });
        let schema = json!({
            "properties": {
                "url": marked,
                "net": { "properties": { "properties": { "properties": { "key": marked } }, "x": true } },
                "table": { KEYWORD: true, "properties": { "in": marked } },
            },
            "$defs": { "url": { "type": "string" } },
            // A value, not a schema.
            "default": { KEYWORD: 1 },
        });
        assert_eq!(
            check(&schema).unwrap(),
            ["net.properties.key", "table", "url"]
        );
    }

    #[test]
    fn it_is_refused_elsewhere() {
        let marked = json!({ KEYWORD: true });
        let in_a = |schema: Value| json!({ "properties": { "a": schema } });
        let certain = "only be at an item that `properties` leads to";
        for (schema, expected) in [
            (marked.clone(), certain),
            (json!({ "$defs": { "a": marked } }), certain),
            (json!({ "$defs": { "a": in_a(marked.clone()) } }), certain),
            (json!({ "additionalProperties": marked }), certain),
            (json!({ "anyOf": [in_a(marked.clone())] }), certain),
            (json!({ "if": in_a(marked.clone()) }), certain),
            (in_a(json!({ "items": marked })), certain),
            (in_a(json!({ "items": in_a(marked.clone()) })), certain),
            (in_a(json!({ KEYWORD: false })), "can only be `true`"),
            (
                in_a(json!({ "x-rmod-other": 1 })),
                "no keyword `x-rmod-other`",
            ),
            (
                json!({ "properties": { "a": marked, "b": { "$ref": "#/properties/a" } } }),
                "references can only lead to `#/$defs/...`, at `/properties/b/$ref`",
            ),
        ] {
            let error = check(&schema).unwrap_err();
            assert!(error.contains(expected), "{schema}: {error}");
        }
        // Without it, others can lead anywhere.
        check(&json!({ "properties": { "a": true, "b": { "$ref": "#/properties/a" } } })).unwrap();
    }
}
