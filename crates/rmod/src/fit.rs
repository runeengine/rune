//! Whether what a mod passes on fits the schemas on both sides, as far as that can be told without a value.
//!
//! Whether one schema allows all that another does cannot be decided in general. So this looks at the simple
//! keywords, and says nothing where others have a say.

use crate::config_schema::{About, ConfigSchema};
use crate::{Dependency, Item, Manifest, project_only};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// Most schemas that are looked at for one item: they may refer to each other without end.
const MAX_SCHEMAS: usize = 256;

/// What is wrong with what a mod writes in the config of another.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fit {
    /// What cannot work.
    pub errors: Vec<String>,
    /// What does not work with every value, or only with luck.
    pub warnings: Vec<String>,
}

/// Checks that `schema`, that of the config of the mod with `manifest`, has the items that the mod passes on.
pub(crate) fn check_bound(manifest: &Manifest, schema: &Value) -> Result<(), String> {
    for (name, dependency) in &manifest.dependencies {
        for (item, from) in &dependency.bind {
            if matches!(find(schema, from), Found::No | Found::NotNamed) {
                return Err(format!(
                    "it has no `{from}`, which `bind` passes to `{name}` as `{item}`"
                ));
            }
        }
    }
    Ok(())
}

impl ConfigSchema {
    /// Checks by this schema, that of a mod called `name`, what another writes in its config as
    /// `dependency` says. `own` is the schema of that other mod, if it takes a config.
    ///
    /// Assets that this schema finds in what the other decides itself are errors if the check that it was
    /// [parsed](Self::parse) with refuses them.
    pub fn check_dependency(
        &self,
        name: &str,
        dependency: &Dependency,
        own: Option<&ConfigSchema>,
    ) -> Fit {
        let mut fit = Fit::default();
        self.check_values(name, dependency, &mut fit);
        self.check_project_only(name, dependency, own, &mut fit);
        if let Some(own) = own {
            for (item, from) in &dependency.bind {
                let theirs = match find(self.schema(), item) {
                    Found::Yes(schemas) => Limits::new(self, &schemas),
                    Found::No => {
                        fit.errors.push(format!(
                            "`{name}` does not take `{item}`, which is passed to it"
                        ));
                        continue;
                    }
                    Found::NotNamed => {
                        fit.warnings.push(format!(
                            "the schema of `{name}` does not name `{item}`, which is passed to it"
                        ));
                        continue;
                    }
                    Found::Unknown => continue,
                };
                let Found::Yes(schemas) = find(own.schema(), from) else {
                    continue;
                };
                match Limits::new(own, &schemas).against(&theirs) {
                    Ok(more) => fit.warnings.extend(more.into_iter().map(|more| {
                        format!("`{from}` {more}, but is passed to `{name}` as `{item}`")
                    })),
                    Err(reason) => fit.errors.push(format!(
                        "no value of `{from}` can be passed to `{name}` as `{item}`: {reason}"
                    )),
                }
            }
        }
        for required in required(self.schema(), &[self.schema()]) {
            let item = Item::new(vec![required.to_owned()]);
            let is_bound = dependency.bind.get(&item);
            let is_given = dependency.config.contains_key(required)
                || is_bound.is_some_and(|from| own.is_some_and(|own| is_required(own, from)))
                // In parts, which may be enough.
                || dependency.bind.keys().any(|bound| *bound != item && bound.parts()[0] == required);
            if !is_given {
                fit.warnings.push(match is_bound {
                    Some(from) => format!(
                        "`{name}` requires `{item}`, but `{from}`, which is passed as that, may be left \
                         out"
                    ),
                    None => format!("`{name}` requires `{item}`, which is not passed to it"),
                });
            }
        }
        fit
    }

    /// Checks that the other mod leaves to the project what only that decides.
    fn check_project_only(
        &self,
        name: &str,
        dependency: &Dependency,
        own: Option<&ConfigSchema>,
        fit: &mut Fit,
    ) {
        let own_items = own.map(ConfigSchema::project_only).unwrap_or_default();
        for item in self.project_only() {
            let (first, rest) = item.parts().split_first().expect("an item has a key");
            let value = rest
                .iter()
                .fold(dependency.config.get(first), |value, part| {
                    value.and_then(|value| value.get(part))
                });
            if value.is_some() {
                fit.errors.push(format!(
                    "only the project can decide `{item}` of `{name}`, but `config` has it: pass \
                     it on with `bind`, or leave it out"
                ));
            }
            for (bound, from) in &dependency.bind {
                let (item, bound) = (item.parts(), bound.parts());
                // Either can be in the other.
                if !item.starts_with(bound) && !bound.starts_with(item) {
                    continue;
                }
                let rest = item.get(bound.len()..).unwrap_or_default();
                let from = Item::new([from.parts(), rest].concat());
                let is_marked = |own: &Item| from.parts().starts_with(own.parts());
                if !own_items.iter().any(is_marked) {
                    fit.warnings.push(format!(
                        "only the project can decide `{}` of `{name}`, but nothing says so of \
                         `{from}`, which is passed as that: add `\"{}\": true` to it",
                        Item::new([bound, rest].concat()),
                        project_only::KEYWORD
                    ));
                }
            }
        }
    }

    /// Checks the values that the other mod decides.
    fn check_values(&self, name: &str, dependency: &Dependency, fit: &mut Fit) {
        let config = Value::Object(dependency.config.clone());
        for error in self.validate(&config).err().into_iter().flatten() {
            let is_theirs = match &error.about {
                About::Unexpected(_) => true,
                // Others may write that.
                About::Missing(_) => false,
                // What is wrong with a table may be mended by what others write there.
                About::Value => {
                    let mut value = Some(&config);
                    for part in &error.path {
                        value = value.and_then(|value| match value {
                            Value::Array(items) => items.get(part.parse::<usize>().ok()?),
                            value => value.get(part),
                        });
                    }
                    value.is_some_and(|value| !value.is_object())
                }
            };
            if is_theirs {
                fit.errors.push(format!(
                    "`{name}` does not take what `config` has for it: {error}"
                ));
            }
        }
    }
}

/// What a schema says of an item.
enum Found<'a> {
    /// These schemas are for it, all of them.
    Yes(Vec<&'a Value>),
    /// There can be none.
    No,
    /// There can be one, but nothing says so.
    NotNamed,
    /// There is more to the schema than is looked at here.
    Unknown,
}

fn find<'a>(top: &'a Value, item: &Item) -> Found<'a> {
    let mut schemas = vec![top];
    for part in item.parts() {
        schemas = match step(top, &schemas, part) {
            Found::Yes(next) => next,
            other => return other,
        };
    }
    Found::Yes(schemas)
}

/// What is said of the field `part` of an object that `schemas` are for.
fn step<'a>(top: &'a Value, schemas: &[&'a Value], part: &str) -> Found<'a> {
    let All { schemas, mut more } = all(top, schemas);
    let mut found = Vec::new();
    for schema in schemas {
        let Value::Object(schema) = schema else {
            if *schema == Value::Bool(false) {
                return Found::No;
            }
            continue;
        };
        let named = schema.get("properties").and_then(|p| p.get(part));
        if schema.contains_key("patternProperties") {
            more = true;
            found.extend(named);
            continue;
        }
        match named.or(schema.get("additionalProperties")) {
            Some(Value::Bool(false)) => return Found::No,
            Some(schema) => found.push(schema),
            None => {}
        }
    }
    if !found.is_empty() {
        Found::Yes(found)
    } else if more {
        Found::Unknown
    } else {
        Found::NotNamed
    }
}

/// All schemas that have to be met.
struct All<'a> {
    schemas: Vec<&'a Value>,
    /// Whether there are more that have a say.
    more: bool,
}

/// `schemas` and those that they refer to.
fn all<'a>(top: &'a Value, schemas: &[&'a Value]) -> All<'a> {
    let mut all: Vec<&Value> = Vec::new();
    let mut left = schemas.to_vec();
    let mut more = false;
    while let Some(schema) = left.pop() {
        if all.iter().any(|other| std::ptr::eq(*other, schema)) {
            continue;
        }
        if all.len() == MAX_SCHEMAS {
            more = true;
            break;
        }
        all.push(schema);
        left.extend(
            schema
                .get("allOf")
                .and_then(Value::as_array)
                .into_iter()
                .flatten(),
        );
        if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
            match follow(top, reference) {
                Some(schema) => left.push(schema),
                None => more = true,
            }
        }
        more |= ["anyOf", "oneOf", "if", "dependentSchemas", "$dynamicRef"]
            .iter()
            .any(|keyword| schema.get(keyword).is_some());
    }
    All { schemas: all, more }
}

/// The schema that `reference` leads to, if that is a JSON pointer.
fn follow<'a>(top: &'a Value, reference: &str) -> Option<&'a Value> {
    let mut pointer = Vec::new();
    let mut bytes = reference.strip_prefix('#')?.bytes();
    while let Some(byte) = bytes.next() {
        pointer.push(if byte == b'%' {
            let digits = [bytes.next()?, bytes.next()?];
            u8::from_str_radix(str::from_utf8(&digits).ok()?, 16).ok()?
        } else {
            byte
        });
    }
    top.pointer(str::from_utf8(&pointer).ok()?)
}

/// The fields that `schemas` require of an object.
fn required<'a>(top: &'a Value, schemas: &[&'a Value]) -> BTreeSet<&'a str> {
    let all = all(top, schemas).schemas.into_iter();
    let lists = all.filter_map(|schema| schema.get("required")?.as_array());
    lists.flatten().filter_map(Value::as_str).collect()
}

/// Whether every config has `item`, by its schema.
fn is_required(schema: &ConfigSchema, item: &Item) -> bool {
    let top = schema.schema();
    let mut schemas = vec![top];
    for part in item.parts() {
        if !required(top, &schemas).contains(part.as_str()) {
            return false;
        }
        schemas = match step(top, &schemas, part) {
            Found::Yes(next) => next,
            _ => Vec::new(),
        };
    }
    true
}

/// The kinds of values whose size can be limited: their type, the keywords for that, and what is limited.
const SIZES: [(&str, &str, &str, &str); 3] = [
    ("integer", "minimum", "maximum", ""),
    ("string", "minLength", "maxLength", " characters"),
    ("array", "minItems", "maxItems", " items"),
];

/// A limit, and whether the limit itself is out.
type Limit = Option<(f64, bool)>;

/// What the simple keywords say of an item.
struct Limits<'a> {
    /// `None` for any. Numbers are `integer` and `number`.
    types: Option<BTreeSet<&'a str>>,
    /// The only values that will do.
    values: Option<Vec<&'a Value>>,
    /// The least and the most, as in [`SIZES`].
    sizes: [(Limit, Limit); 3],
    /// The kind of asset that it is.
    asset: Option<&'a str>,
}

impl<'a> Limits<'a> {
    /// What `schemas`, which are in `schema`, say.
    fn new(schema: &'a ConfigSchema, schemas: &[&'a Value]) -> Self {
        let mut limits = Self {
            types: None,
            values: None,
            sizes: [(None, None); 3],
            asset: None,
        };
        let all = all(schema.schema(), schemas).schemas;
        for keywords in all.into_iter().filter_map(Value::as_object) {
            limits.add(keywords, schema.asset_keyword());
        }
        limits
    }

    fn add(&mut self, schema: &'a Map<String, Value>, asset: Option<&str>) {
        if let Some(types) = schema.get("type") {
            let types = types
                .as_array()
                .map_or(std::slice::from_ref(types), Vec::as_slice);
            let mut types: BTreeSet<_> = types.iter().filter_map(Value::as_str).collect();
            if types.contains("number") {
                types.insert("integer");
            }
            self.types = Some(match self.types.take() {
                Some(others) => &others & &types,
                None => types,
            });
        }
        let only = schema.get("const").map(std::slice::from_ref);
        let values = schema.get("enum").and_then(Value::as_array);
        for values in only.into_iter().chain(values.map(Vec::as_slice)) {
            self.values = Some(match self.values.take() {
                Some(mut others) => {
                    others.retain(|value| values.contains(value));
                    others
                }
                None => values.iter().collect(),
            });
        }
        let number = |keyword: &str| schema.get(keyword).and_then(Value::as_f64);
        for ((_, least, most, _), (min, max)) in SIZES.iter().zip(&mut self.sizes) {
            *min = higher(*min, number(least).map(|n| (n, false)));
            *max = lower(*max, number(most).map(|n| (n, false)));
        }
        let (min, max) = &mut self.sizes[0];
        *min = higher(*min, number("exclusiveMinimum").map(|n| (n, true)));
        *max = lower(*max, number("exclusiveMaximum").map(|n| (n, true)));
        if let Some(kind) = asset.and_then(|keyword| schema.get(keyword)?.as_str()) {
            self.asset = Some(kind);
        }
    }

    /// Whether `value` is one that will do.
    fn allow(&self, value: &Value) -> bool {
        let (name, size) = match value {
            Value::Null => ("null", None),
            Value::Bool(_) => ("boolean", None),
            Value::Object(_) => ("object", None),
            Value::Number(number) => {
                let number = number.as_f64().unwrap_or_default();
                let is_whole = number.fract() == 0.0;
                (
                    if is_whole { "integer" } else { "number" },
                    Some((0, number)),
                )
            }
            Value::String(text) => ("string", Some((1, count(text.chars().count())))),
            Value::Array(items) => ("array", Some((2, count(items.len())))),
        };
        self.types.as_ref().is_none_or(|types| types.contains(name))
            && self
                .values
                .as_ref()
                .is_none_or(|values| values.contains(&value))
            && size.is_none_or(|(index, size)| {
                let (min, max) = self.sizes[index];
                min.is_none_or(|(min, out)| size > min || (size == min && !out))
                    && max.is_none_or(|(max, out)| size < max || (size == max && !out))
            })
    }

    /// Compares what is passed on, by these, with what is taken, by `theirs`. Fails if no value will do for
    /// both. Otherwise returns what these allow besides.
    fn against(&self, theirs: &Self) -> Result<Vec<String>, String> {
        let mut more = Vec::new();
        if theirs.asset != self.asset
            && let Some(kind) = theirs.asset
        {
            more.push(format!("is not marked as an asset, of the kind `{kind}`"));
        }
        if let Some(values) = &self.values {
            let (fit, not): (Vec<&Value>, Vec<&Value>) =
                values.iter().partition(|value| theirs.allow(value));
            let not: Vec<_> = not.iter().map(ToString::to_string).collect();
            let not = format!("`{}`", not.join("`, `"));
            if fit.is_empty() {
                return Err(format!("it does not take {not}"));
            }
            if fit.len() < values.len() {
                more.push(format!("can be {not}"));
            }
            return Ok(more);
        }
        if let Some(taken) = &theirs.types {
            let types = |types: &BTreeSet<&str>| {
                let is_shown = |t: &&&str| **t != "integer" || !types.contains("number");
                let types: Vec<_> = types.iter().filter(is_shown).copied().collect();
                types.join(" or ")
            };
            match &self.types {
                None => more.push(format!("can be of any type, not only {}", types(taken))),
                Some(own) if own.is_disjoint(taken) => {
                    return Err(format!("it takes {}, not {}", types(taken), types(own)));
                }
                Some(own) if !own.is_subset(taken) => {
                    more.push(format!("can be {}, not only {}", types(own), types(taken)));
                }
                Some(_) => {}
            }
        }
        if let Some(values) = &theirs.values {
            if !values.iter().any(|value| self.allow(value)) {
                return Err("it only takes certain values, which this cannot be".to_owned());
            }
            more.push("can be more than the few values that are taken".to_owned());
            return Ok(more);
        }
        for (index, (name, _, _, unit)) in SIZES.iter().enumerate() {
            // Without a type, that was said above.
            let Some(own) = self.types.as_ref().filter(|types| types.contains(name)) else {
                continue;
            };
            let ((own_min, own_max), (min, max)) = (self.sizes[index], theirs.sizes[index]);
            let is_empty = |min: Limit, max: Limit| {
                min.zip(max)
                    .is_some_and(|((min, a), (max, b))| min > max || (min == max && (a || b)))
            };
            if (is_empty(own_min, max) || is_empty(min, own_max))
                && own
                    .iter()
                    .all(|t| t == name || (*name == "integer" && *t == "number"))
            {
                return Err("it takes others".to_owned());
            }
            if let Some((least, _)) = min.filter(|_| higher(own_min, min) != own_min) {
                more.push(format!("can be less than {least}{unit}"));
            }
            if let Some((most, _)) = max.filter(|_| lower(own_max, max) != own_max) {
                more.push(format!("can be more than {most}{unit}"));
            }
        }
        Ok(more)
    }
}

#[expect(clippy::cast_precision_loss, reason = "limits are compared as such")]
fn count(count: usize) -> f64 {
    count as f64
}

/// The stricter of two lower limits.
fn higher(a: Limit, b: Limit) -> Limit {
    match (a, b) {
        (Some(a), Some(b)) if b.0 > a.0 || (b.0 == a.0 && b.1) => Some(b),
        (Some(a), _) => Some(a),
        (None, b) => b,
    }
}

/// The stricter of two upper limits.
fn lower(a: Limit, b: Limit) -> Limit {
    match (a, b) {
        (Some(a), Some(b)) if b.0 < a.0 || (b.0 == a.0 && b.1) => Some(b),
        (Some(a), _) => Some(a),
        (None, b) => b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AssetKeyword, Keywords};
    use serde_json::json;

    fn schema(properties: &Value, extra: &Value) -> ConfigSchema {
        let mut schema = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "properties": properties
        });
        let extra = extra.as_object().unwrap().clone();
        schema.as_object_mut().unwrap().extend(extra);
        let keywords = Keywords {
            reserved: &[],
            asset: Some(AssetKeyword {
                name: "x-asset",
                kinds: &["image", "file"],
            }),
        };
        let refuse = |_: &str, _: &str| Err("a mod cannot name an asset".to_owned());
        ConfigSchema::parse(&schema.to_string(), keywords, refuse).unwrap()
    }

    fn manifest(dependency: &str) -> Manifest {
        format!(
            "[mod]\nname = \"a\"\nversion = \"1.0.0\"\nentry = \"a.wasm\"\n\
             [config]\nschema = \"a.json\"\n\
             [dependencies.b]\nversion = \"1\"\n{dependency}"
        )
        .parse()
        .unwrap()
    }

    fn fit(own: &ConfigSchema, theirs: &ConfigSchema, dependency: &str) -> Fit {
        theirs.check_dependency("b", &manifest(dependency).dependencies["b"], Some(own))
    }

    #[test]
    fn what_is_bound_has_to_be_in_the_schema() {
        let properties = json!({
            "a": { "$ref": "#/$defs/a%20table" },
            "list": { "type": "array" },
            "either": { "anyOf": [{ "properties": { "x": true } }, true] },
            "by_name": { "additionalProperties": { "properties": { "on": true } } }
        });
        let defs = json!({ "$defs": { "a table": {
            "allOf": [{ "properties": { "b": true } }, { "$ref": "#/$defs/a%20table" }]
        } } });
        let schema = schema(&properties, &defs);
        let check = |from: &str| {
            let manifest = manifest(&format!("bind.z = '{from}'"));
            check_bound(&manifest, schema.schema())
        };
        for from in ["a", "a.b", "list", "either.y", "by_name.x", "by_name.x.on"] {
            assert_eq!(check(from), Ok(()), "{from}");
        }
        for from in ["b", "a.c", "list.x", "by_name.x.off"] {
            let error = check(from).unwrap_err();
            assert!(error.contains(&format!("no `{from}`")), "{error}");
        }
    }

    #[test]
    fn schemas_of_what_is_passed_are_compared() {
        for (own, theirs, error, warning) in [
            (
                json!({ "type": "integer" }),
                json!({ "type": "number" }),
                "",
                "",
            ),
            (
                json!({ "type": "string" }),
                json!({ "type": "number" }),
                "takes number, not string",
                "",
            ),
            (
                json!({ "type": "number" }),
                json!({ "type": "integer" }),
                "",
                "can be number, not only integer",
            ),
            (json!(true), json!({ "type": "integer" }), "", "any type"),
            (
                json!({ "type": "integer", "minimum": 0, "maximum": 1000 }),
                json!({ "type": "integer", "minimum": 0, "maximum": 500 }),
                "",
                "can be more than 500",
            ),
            (
                json!({ "type": "integer", "minimum": 0 }),
                json!({ "type": "integer", "exclusiveMinimum": 0 }),
                "",
                "can be less than 0",
            ),
            (
                json!({ "type": "integer", "minimum": 1, "maximum": 2 }),
                json!({ "type": "integer", "minimum": 0, "maximum": 500 }),
                "",
                "",
            ),
            (
                json!({ "type": "integer", "minimum": 10 }),
                json!({ "type": "integer", "exclusiveMaximum": 10 }),
                "takes others",
                "",
            ),
            (
                json!({ "type": "string" }),
                json!({ "type": "string", "maxLength": 5 }),
                "",
                "more than 5 characters",
            ),
            (
                json!({ "enum": ["a", "b"] }),
                json!({ "enum": ["b", "c"] }),
                "",
                "can be `\"a\"`",
            ),
            (
                json!({ "enum": ["a"] }),
                json!({ "enum": ["b"] }),
                "does not take `\"a\"`",
                "",
            ),
            (json!({ "const": 5 }), json!({ "maximum": 5 }), "", ""),
            (
                json!({ "type": "integer" }),
                json!({ "enum": ["b"] }),
                "certain values",
                "",
            ),
            (
                json!({ "type": "string" }),
                json!({ "type": "string", "x-asset": "image" }),
                "",
                "not marked as an asset",
            ),
            // Not looked into.
            (
                json!({ "type": "integer" }),
                json!({ "not": { "const": 1 } }),
                "",
                "",
            ),
        ] {
            let what = format!("{own} {theirs}");
            let own = schema(&json!({ "x": own }), &json!({}));
            let theirs = schema(
                &json!({ "y": { "$ref": "#/$defs/y" } }),
                &json!({ "$defs": { "y": theirs } }),
            );
            let fit = fit(&own, &theirs, "bind.y = \"x\"");
            for (found, expected) in [(fit.errors, error), (fit.warnings, warning)] {
                assert_eq!(
                    found.len(),
                    usize::from(!expected.is_empty()),
                    "{what}: {found:?}"
                );
                assert!(
                    found.iter().all(|m| m.contains(expected)),
                    "{what}: {found:?}"
                );
            }
        }
    }

    #[test]
    fn values_and_required_items_are_checked() {
        let own = schema(&json!({ "x": { "type": "integer" } }), &json!({}));
        let strict = schema(
            &json!({ "x": { "type": "integer" } }),
            &json!({ "required": ["x"] }),
        );
        let theirs = schema(
            &json!({
                "y": { "type": "integer", "maximum": 5 },
                "image": { "type": "string", "x-asset": "image" }
            }),
            &json!({ "required": ["y"], "additionalProperties": false, "minProperties": 2 }),
        );
        for (own, dependency, errors, warnings) in [
            (&own, "config.y = 5", &[][..], &[][..]),
            (&own, "config.y = 6", &["`y`: 6 is greater"], &[]),
            (
                &own,
                "config = { y = 5, z = 1 }",
                &["'z' was unexpected"],
                &[],
            ),
            (
                &own,
                "config = { y = 5, image = \"a.png\" }",
                &["`image`: a mod cannot name an asset"],
                &[],
            ),
            (&own, "", &[], &["requires `y`, which is not passed"]),
            (
                &own,
                "bind.y = \"x\"",
                &[],
                &[
                    "`x` can be more than 5",
                    "`x`, which is passed as that, may be left out",
                ],
            ),
            (&strict, "bind.y = \"x\"", &[], &["`x` can be more than 5"]),
            (
                &own,
                "bind = { y = \"x\", z = \"x\" }\nconfig.y = 1",
                &["does not take `z`"],
                &["`x` can be more than 5"],
            ),
        ] {
            let fit = fit(own, &theirs, dependency);
            for (found, expected) in [(fit.errors, errors), (fit.warnings, warnings)] {
                assert_eq!(found.len(), expected.len(), "{dependency}: {found:?}");
                for (found, expected) in found.iter().zip(expected) {
                    assert!(found.contains(expected), "{dependency}: {found}");
                }
            }
        }
    }

    #[test]
    fn what_only_the_project_decides_is_left_to_it() {
        let marked = json!({ "x-rmod-project-only": true });
        let theirs =
            json!({ "url": marked, "net": { "properties": { "key": marked, "size": true } } });
        let theirs = schema(&theirs, &json!({}));
        let own =
            json!({ "mine": marked, "any": true, "part": { "properties": { "key": marked } } });
        let own = schema(&own, &json!({}));
        for (dependency, error, warning) in [
            ("", "", ""),
            ("config.net.size = 1", "", ""),
            (
                "config.url = 1",
                "decide `url` of `b`, but `config` has it",
                "",
            ),
            (
                "config.net.key = {}",
                "decide `net.key` of `b`, but `config` has it",
                "",
            ),
            ("bind.url = \"mine\"", "", ""),
            ("bind.url.x = \"mine\"", "", "does not name `url.x`"),
            ("bind.net = \"part\"", "", ""),
            ("bind.url = \"any\"", "", "nothing says so of `any`"),
            (
                "bind.net = \"any\"",
                "",
                "`net.key` of `b`, but nothing says so of `any.key`",
            ),
            ("bind.url = \"mine\"\nconfig.url = 1", "`config` has it", ""),
        ] {
            let fit = fit(&own, &theirs, dependency);
            for (found, expected) in [(fit.errors, error), (fit.warnings, warning)] {
                assert_eq!(
                    found.len(),
                    usize::from(!expected.is_empty()),
                    "{dependency}: {found:?}"
                );
                assert!(
                    found.iter().all(|m| m.contains(expected)),
                    "{dependency}: {found:?}"
                );
            }
        }
    }
}
