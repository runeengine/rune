//! The JSON Schema of a mod's config: checking it when the mod is published, and configs by it
//! before a project runs. Those of components are checked in the same way.
//!
//! Published versions are never replaced, so what is let through here has to be read for good.
//! When in doubt it is refused: to allow more later breaks nothing.

use crate::passing::{depth, show_path};
use crate::{Item, Keywords, Manifest, project_only};
use jsonschema::error::ValidationErrorKind;
use jsonschema::{Draft, Keyword, PatternOptions, ValidationError, ValidationOptions, Validator};
use serde_json::{Value, json};
use std::fmt;
use std::sync::Arc;

/// The only draft, so that every tool reads a schema the same way.
const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

/// Limits, since schemas come from anyone and are checked by registries.
const MAX_SIZE: usize = 256 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_PATTERNS: usize = 256;
/// Most bytes a compiled pattern may take.
const MAX_PATTERN_SIZE: usize = 1024 * 1024;

/// Keywords whose value is a schema.
pub(crate) const SCHEMA: [&str; 11] = [
    "additionalProperties",
    "contains",
    "contentSchema",
    "else",
    "if",
    "items",
    "not",
    "propertyNames",
    "then",
    "unevaluatedItems",
    "unevaluatedProperties",
];
/// Keywords whose value is a list of schemas.
pub(crate) const SCHEMA_LIST: [&str; 4] = ["allOf", "anyOf", "oneOf", "prefixItems"];
/// Keywords whose value has schemas by names of the author's.
pub(crate) const SCHEMA_MAP: [&str; 4] = [
    "$defs",
    "dependentSchemas",
    "patternProperties",
    "properties",
];

/// Most characters of a message about a config: it may quote a whole table.
const MAX_MESSAGE: usize = 300;

/// The JSON Schema of a mod's config, which configs are checked by.
#[derive(Debug)]
pub struct ConfigSchema {
    validator: Validator,
    schema: Value,
    asset_keyword: Option<String>,
}

/// What is wrong with a config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// The keys, and places in lists, that lead to what is wrong. None for the config itself.
    pub path: Vec<String>,
    pub about: About,
    /// `path` as people write it, such as `layers.water.depth` or `enemies[2]`. Empty for the config
    /// itself, as when an item is missing at its top.
    pub item: String,
    pub message: String,
}

/// What a [`ConfigError`] is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum About {
    /// What is there.
    Value,
    /// This field is missing there.
    Missing(String),
    /// These fields must not be there.
    Unexpected(Vec<String>),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.item.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "`{}`: {}", self.item, self.message)
        }
    }
}

impl ConfigSchema {
    /// Reads a schema, or says why it is not
    /// [one that can be published](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#config-schemas).
    ///
    /// `keywords` are those of a runtime. `check_asset` is given what
    /// [the one for assets](Keywords::asset) says, and the string in a config that it is about. It
    /// says why that is no such asset.
    pub fn parse(
        schema: &str,
        keywords: Keywords<'_>,
        check_asset: impl Fn(&str, &str) -> Result<(), String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let schema = check(schema, keywords)?;
        let mut options = options();
        if let Some(asset) = keywords.asset {
            let check: Arc<CheckAsset> = Arc::new(check_asset);
            options = options.with_keyword(asset.name, move |_, kind, _| {
                Ok(Box::new(Asset {
                    kind: kind.as_str().unwrap_or_default().to_owned(),
                    check: Arc::clone(&check),
                }))
            });
        }
        let validator = options.build(&schema).map_err(|e| e.to_string())?;
        Ok(Self {
            validator,
            schema,
            asset_keyword: keywords.asset.map(|asset| asset.name.to_owned()),
        })
    }

    pub(crate) fn schema(&self) -> &Value {
        &self.schema
    }

    /// The keyword that says that a string is an asset.
    pub(crate) fn asset_keyword(&self) -> Option<&str> {
        self.asset_keyword.as_deref()
    }

    /// The items that only the project decides, each with all in it (see [`Configs::check_project_only`]).
    ///
    /// [`Configs::check_project_only`]: crate::Configs::check_project_only
    pub fn project_only(&self) -> Vec<Item> {
        project_only::items(&self.schema)
    }

    /// Checks that it has the items of the mod's own config that the mod, whose `manifest` this is, passes
    /// on, as far as that can be told.
    pub fn check_bound(&self, manifest: &Manifest) -> Result<(), String> {
        crate::fit::check_bound(manifest, &self.schema)
    }

    /// Checks `config`, a config as the mod would get it. Defaults of the schema are not put in.
    pub fn validate(&self, config: &Value) -> Result<(), Vec<ConfigError>> {
        let errors: Vec<_> = self
            .validator
            .iter_errors(config)
            .map(|e| {
                let parts = e.instance_path().as_str().split('/').skip(1);
                let path: Vec<_> = parts
                    .map(|part| part.replace("~1", "/").replace("~0", "~"))
                    .collect();
                ConfigError {
                    item: show_path(config, &path),
                    path,
                    about: about(e.kind()),
                    message: shortened(&e.to_string()),
                }
            })
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

type CheckAsset = dyn Fn(&str, &str) -> Result<(), String> + Send + Sync;

/// The keyword for assets, in one schema. As keywords for strings do, it says nothing of other values.
struct Asset {
    kind: String,
    check: Arc<CheckAsset>,
}

impl<'i> Keyword<'i> for Asset {
    fn validate(&self, instance: &'i Value) -> Result<(), ValidationError<'i>> {
        let Value::String(path) = instance else {
            return Ok(());
        };
        (self.check)(&self.kind, path).map_err(ValidationError::custom)
    }

    fn is_valid(&self, instance: &'i Value) -> bool {
        self.validate(instance).is_ok()
    }
}

/// `message` on one line, of a limited length. It has text of the config and of the schema, which
/// is not to be read as commands by a terminal.
fn shortened(message: &str) -> String {
    let mut chars = message.chars();
    let mut short: String = chars.by_ref().take(MAX_MESSAGE).collect();
    if chars.next().is_some() {
        short += "...";
    }
    short.replace(char::is_control, "?")
}

fn about(kind: &ValidationErrorKind) -> About {
    match kind {
        ValidationErrorKind::Required { property } => {
            About::Missing(property.as_str().unwrap_or_default().to_owned())
        }
        ValidationErrorKind::AdditionalProperties { unexpected }
        | ValidationErrorKind::UnevaluatedProperties { unexpected } => {
            About::Unexpected(unexpected.clone())
        }
        _ => About::Value,
    }
}

/// Checks that `schema` is one of a config, by the `keywords` of a runtime, and returns it, or says
/// why it is not.
pub fn check(schema: &str, keywords: Keywords<'_>) -> Result<Value, String> {
    let (schema, walk) = read(schema, keywords)?;
    if walk.project_only
        && let Some(at_reference) = &walk.reference
    {
        return Err(format!(
            "with `{}` in it, references can only lead to `#/$defs/...`{at_reference}",
            project_only::KEYWORD
        ));
    }
    if walk.patterns > MAX_PATTERNS {
        return Err(format!("it has more than {MAX_PATTERNS} patterns"));
    }
    check_all(&schema, &walk.definitions)?;
    Ok(schema)
}

/// What the schemas of a mod's components may still have. The limits of one schema are for all of them together, so
/// that a mod with many takes no longer to check.
pub(crate) struct ComponentLimits {
    size: usize,
    patterns: usize,
}

impl Default for ComponentLimits {
    fn default() -> Self {
        Self {
            size: MAX_SIZE,
            patterns: MAX_PATTERNS,
        }
    }
}

/// Checks that `schema` is one of a component, by the `keywords` of a runtime, and returns it, or says why it is not.
/// Those of all components of a mod have to fit the limits together, which only
/// [`Package::check_schemas`](crate::Package::check_schemas) checks.
pub fn check_component_schema(schema: &str, keywords: Keywords<'_>) -> Result<Value, String> {
    check_component(schema, keywords, &mut ComponentLimits::default())
}

/// Checks that `schema` is one of a component, within what is `left` for it, which it takes from.
pub(crate) fn check_component(
    schema: &str,
    keywords: Keywords<'_>,
    left: &mut ComponentLimits,
) -> Result<Value, String> {
    left.size = left.size.checked_sub(schema.len()).ok_or_else(|| {
        let max = MAX_SIZE / 1024;
        format!("the schemas of all components together are larger than {max} KiB")
    })?;
    let (schema, walk) = read(schema, keywords)?;
    if walk.project_only {
        return Err(format!(
            "`{}` is for configs: mods do not decide what is in the scenes of a project",
            project_only::KEYWORD
        ));
    }
    left.patterns = left.patterns.checked_sub(walk.patterns).ok_or_else(|| {
        format!("the schemas of all components together have more than {MAX_PATTERNS} patterns")
    })?;
    check_all(&schema, &walk.definitions)?;
    Ok(schema)
}

/// Reads `schema` and checks what does not take building a validator of it.
fn read<'a>(schema: &str, keywords: Keywords<'a>) -> Result<(Value, Walk<'a>), String> {
    if schema.len() > MAX_SIZE {
        return Err(format!("it is larger than {} KiB", MAX_SIZE / 1024));
    }
    let schema: Value = serde_json::from_str(schema).map_err(|e| format!("not JSON: {e}"))?;
    if depth(&schema) > MAX_DEPTH {
        return Err(format!("it is nested deeper than {MAX_DEPTH} levels"));
    }
    let Value::Object(top) = &schema else {
        return Err("it must be an object".to_owned());
    };
    if top.get("$schema").and_then(Value::as_str) != Some(DRAFT) {
        return Err(format!("it must have `\"$schema\": \"{DRAFT}\"`"));
    }
    if top.get("type").and_then(Value::as_str) != Some("object") {
        return Err(
            "it must have `\"type\": \"object\"` at the top, as a TOML table is one".into(),
        );
    }
    jsonschema::draft202012::meta::validate(&schema)
        .map_err(|e| format!("{e}{}", at(e.instance_path().as_str())))?;

    let mut walk = Walk {
        keywords,
        patterns: 0,
        definitions: Vec::new(),
        project_only: false,
        reference: None,
    };
    walk.schema(&schema, "")?;
    Ok((schema, walk))
}

/// Builds a validator of all of the schema, which finds what the meta-schema does not say: references that lead
/// nowhere, and patterns that are not regular expressions.
fn check_all(schema: &Value, definitions: &[String]) -> Result<(), String> {
    // Definitions that nothing refers to are not looked at, so refer to all of them.
    let mut schema = schema.clone();
    if !definitions.is_empty() {
        let top = schema.as_object_mut().expect("it is checked before");
        let all_of = top.entry("allOf").or_insert_with(|| json!([]));
        let all_of = all_of.as_array_mut().expect("the meta-schema says so");
        all_of.extend(
            definitions
                .iter()
                .map(|pointer| json!({ "$ref": format!("#{}", fragment(pointer)) })),
        );
    }
    validator(&schema).map(|_| ()).map_err(|e| {
        let path = e.instance_path().as_str();
        if path.ends_with("/pattern") || path.contains("/patternProperties") {
            format!(
                "{e}{}: patterns must be regular expressions without look-around or \
                     backreferences, and not too large",
                at(path)
            )
        } else {
            format!("{e}{}", at(path))
        }
    })
}

fn validator(schema: &Value) -> Result<Validator, ValidationError<'static>> {
    options().build(schema)
}

fn options() -> ValidationOptions<'static> {
    // An engine whose time is linear in the text, whatever the pattern. It has no look-around and
    // no backreferences.
    let patterns = PatternOptions::regex().size_limit(MAX_PATTERN_SIZE);
    jsonschema::options()
        .with_draft(Draft::Draft202012)
        .with_pattern_options(patterns)
}

/// Where in the schema an error is, to put after it. `pointer` is a JSON pointer.
fn at(pointer: &str) -> String {
    if pointer.is_empty() {
        String::new()
    } else {
        format!(", at `{pointer}`")
    }
}

/// `pointer` with everything escaped that a URI fragment cannot have.
pub(crate) fn fragment(pointer: &str) -> String {
    let mut fragment = String::new();
    for byte in pointer.bytes() {
        match byte {
            b'/' | b'~' | b'-' | b'_' | b'.' => fragment.push(byte.into()),
            _ if byte.is_ascii_alphanumeric() => fragment.push(byte.into()),
            _ => fragment += &format!("%{byte:02X}"),
        }
    }
    fragment
}

/// Goes through every schema in a schema, but not through values, such as those of `default`,
/// which may have fields called as keywords are.
struct Walk<'a> {
    keywords: Keywords<'a>,
    patterns: usize,
    /// JSON pointers to the schemas in `$defs`.
    definitions: Vec<String>,
    /// Whether there are items that only the project decides.
    project_only: bool,
    /// Where a reference is that may lead to those, if there is one.
    reference: Option<String>,
}

impl Walk<'_> {
    /// Checks `schema`, which is at the JSON pointer `path` and fits the meta-schema.
    fn schema(&mut self, schema: &Value, path: &str) -> Result<(), String> {
        // Otherwise it is `true` or `false`.
        let Value::Object(schema) = schema else {
            return Ok(());
        };
        for (keyword, value) in schema {
            let here = format!("{path}/{}", escape(keyword));
            match keyword.as_str() {
                "$ref" | "$dynamicRef" if !value.as_str().is_some_and(|r| r.starts_with('#')) => {
                    return Err(format!(
                        "{value} is not in the file: `{keyword}` must start with `#`{}",
                        at(&here)
                    ));
                }
                "$ref" | "$dynamicRef" => {
                    if !value.as_str().is_some_and(project_only::is_apart) {
                        self.reference = Some(at(&here));
                    }
                }
                project_only::KEYWORD => {
                    project_only::check(value, path).map_err(|e| format!("{e}{}", at(&here)))?;
                    self.project_only = true;
                }
                name if name.starts_with(project_only::RESERVED) => {
                    return Err(format!(
                        "there is no keyword `{keyword}`; those that start with `{}` are reserved{}",
                        project_only::RESERVED,
                        at(&here)
                    ));
                }
                // They would change what `#` means below them, or the draft.
                "$id" | "$schema" if !path.is_empty() => {
                    return Err(format!("`{keyword}` can only be at the top{}", at(&here)));
                }
                "pattern" => self.patterns += 1,
                // Of older drafts, which the validator does not read.
                "definitions" | "dependencies" | "$recursiveRef" | "$recursiveAnchor" => {
                    return Err(format!(
                        "`{keyword}` is of an older draft of JSON Schema{}",
                        at(&here)
                    ));
                }
                name if let Some(asset) = self.keywords.asset
                    && name == asset.name =>
                {
                    if !value.as_str().is_some_and(|v| asset.kinds.contains(&v)) {
                        return Err(format!(
                            "{value} is no kind of asset, but only `{}`{}",
                            asset.kinds.join("`, `"),
                            at(&here)
                        ));
                    }
                }
                _ if let Some(start) = self
                    .keywords
                    .reserved
                    .iter()
                    .find(|r| keyword.starts_with(**r)) =>
                {
                    return Err(format!(
                        "there is no keyword `{keyword}`; those that start with `{start}` are \
                         reserved{}",
                        at(&here)
                    ));
                }
                name if SCHEMA.contains(&name) => self.schema(value, &here)?,
                name if SCHEMA_LIST.contains(&name) => {
                    for (index, item) in value.as_array().into_iter().flatten().enumerate() {
                        self.schema(item, &format!("{here}/{index}"))?;
                    }
                }
                name if SCHEMA_MAP.contains(&name) => {
                    for (key, item) in value.as_object().into_iter().flatten() {
                        let here = format!("{here}/{}", escape(key));
                        self.schema(item, &here)?;
                        match name {
                            "$defs" => self.definitions.push(here),
                            "patternProperties" => self.patterns += 1,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// `name` as a part of a JSON pointer.
pub(crate) fn escape(name: &str) -> String {
    name.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYWORDS: Keywords<'_> = Keywords {
        reserved: &["x-other-", "x-engine-"],
        asset: Some(crate::AssetKeyword {
            name: "x-engine-asset",
            kinds: &["image", "sound"],
        }),
    };

    /// A schema with `extra` besides what every one needs.
    fn schema(extra: &Value) -> String {
        let mut schema = json!({ "$schema": DRAFT, "type": "object" });
        let fields = extra.as_object().unwrap().clone();
        schema.as_object_mut().unwrap().extend(fields);
        schema.to_string()
    }

    #[test]
    fn accepts_what_a_config_needs() {
        for extra in [
            json!({}),
            json!({
                "$id": "https://example.com/config.json",
                "title": "Spinner",
                "additionalProperties": false,
                "required": ["text"],
                "properties": {
                    "text": { "type": "string", "pattern": "^\\w+$" },
                    "speed": { "type": "number", "minimum": 0, "default": 1.2 },
                    "layers": {
                        "type": "object",
                        "additionalProperties": { "$ref": "#/$defs/a%20layer~1%25" }
                    }
                },
                "$defs": { "a layer/%": { "type": "object" } }
            }),
            // Names and values that look like keywords.
            json!({
                "properties": { "$ref": { "type": "string" }, "x-engine-a": true, "$id": true },
                "default": { "$ref": "https://example.com", "pattern": "(" }
            }),
            // Schemas that hold themselves.
            json!({
                "properties": { "child": { "$ref": "#" } },
                "allOf": [{ "$ref": "#/$defs/a" }],
                "$defs": { "a": { "$ref": "#/$defs/b" }, "b": { "$ref": "#/$defs/a" } }
            }),
        ] {
            assert!(
                check(&schema(&extra), KEYWORDS).is_ok(),
                "{extra}: {:?}",
                check(&schema(&extra), KEYWORDS)
            );
        }
    }

    #[test]
    fn refuses_what_is_not_a_schema_of_a_config() {
        let draft_7 = "http://json-schema.org/draft-07/schema#";
        for (text, expected) in [
            ("{".to_owned(), "not JSON"),
            ("[]".to_owned(), "must be an object"),
            ("true".to_owned(), "must be an object"),
            (r#"{ "type": "object" }"#.to_owned(), "$schema"),
            (schema(&json!({ "$schema": draft_7 })), "$schema"),
            (
                schema(&json!({ "type": "string" })),
                "`\"type\": \"object\"`",
            ),
            (schema(&json!({ "required": "text" })), "/required"),
            (
                schema(&json!({ "properties": { "a": { "type": "strin" } } })),
                "/properties/a/type",
            ),
        ] {
            let error = check(&text, KEYWORDS).unwrap_err();
            assert!(error.contains(expected), "{text}: {error}");
        }
    }

    #[test]
    fn refuses_what_is_wrong_wherever_it_is() {
        for (wrong, expected) in [
            (
                json!({ "$ref": "https://example.com/a.json" }),
                "not in the file",
            ),
            (json!({ "$ref": "file:///etc/passwd" }), "not in the file"),
            (json!({ "$ref": "other.json" }), "not in the file"),
            (json!({ "$ref": DRAFT }), "not in the file"),
            (json!({ "$dynamicRef": "other.json#a" }), "not in the file"),
            (json!({ "$ref": "#/$defs/missing" }), "missing"),
            (json!({ "$id": "a.json" }), "only be at the top"),
            (json!({ "$schema": DRAFT }), "only be at the top"),
            (json!({ "definitions": {} }), "older draft"),
            (json!({ "x-engine-assets": "image" }), "reserved"),
            (json!({ "x-engine-asset": "file" }), "only `image`, `sound`"),
            (json!({ "x-engine-asset": ["image"] }), "no kind of asset"),
            (json!({ "pattern": "(" }), "regular expressions"),
            (json!({ "pattern": "(?=a)" }), "look-around"),
            (json!({ "pattern": "((a{999}){999}){999}" }), "too large"),
            (
                json!({ "patternProperties": { "(": true } }),
                "regular expressions",
            ),
        ] {
            for extra in [
                json!({ "properties": { "a": wrong } }),
                json!({ "additionalProperties": { "items": wrong } }),
                json!({ "anyOf": [true, { "not": wrong }] }),
                // Nothing refers to these.
                json!({ "$defs": { "a/ %": wrong } }),
                json!({ "$defs": { "a": { "$defs": { "b": { "if": wrong } } } } }),
            ] {
                let error = check(&schema(&extra), KEYWORDS).unwrap_err();
                assert!(error.contains(expected), "{extra}: {error}");
            }
        }
    }

    #[test]
    fn only_the_keywords_given_are_reserved() {
        let schema = schema(&json!({ "x-engine-size": 1 }));
        let keywords = |reserved| Keywords {
            reserved,
            asset: None,
        };
        assert!(check(&schema, keywords(&[])).is_ok());
        assert!(check(&schema, keywords(&["x-other-"])).is_ok());
        check(&schema, KEYWORDS).unwrap_err();
    }

    #[test]
    fn assets_are_checked_wherever_they_are() {
        let schema = schema(&json!({
            "properties": {
                "background": { "$ref": "#/$defs/image" },
                "enemies": { "items": { "properties": { "image": { "$ref": "#/$defs/image" } } } },
                "either": { "anyOf": [{ "type": "integer" }, { "x-engine-asset": "sound" }] }
            },
            "$defs": { "image": { "type": "string", "x-engine-asset": "image" } }
        }));
        let schema = ConfigSchema::parse(&schema, KEYWORDS, |kind, path| {
            if (kind, path) == ("image", "a.png") || (kind, path) == ("sound", "a.ogg") {
                Ok(())
            } else {
                Err(format!("no {kind} `{path}`"))
            }
        })
        .unwrap();
        let config = json!({
            "background": "a.png", "enemies": [{ "image": "a.png" }, {}], "either": "a.ogg"
        });
        assert_eq!(schema.validate(&config), Ok(()));
        assert_eq!(schema.validate(&json!({ "either": 1 })), Ok(()));
        for (config, expected) in [
            (
                json!({ "background": "b.png" }),
                "`background`: no image `b.png`",
            ),
            (
                json!({ "enemies": [{}, { "image": "a.ogg" }] }),
                "`enemies[1].image`: no image `a.ogg`",
            ),
            (
                json!({ "background": 1 }),
                "`background`: 1 is not of type \"string\"",
            ),
        ] {
            let errors = schema.validate(&config).unwrap_err();
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert_eq!(errors[0].to_string(), expected);
        }
        schema.validate(&json!({ "either": "a.png" })).unwrap_err();
    }

    #[test]
    fn a_reference_cannot_reach_out_through_an_unknown_keyword() {
        let hidden = json!({ "a": { "$ref": "https://example.com/a.json" }, "$ref": "#/a" });
        check(&schema(&hidden), KEYWORDS).unwrap_err();
    }

    #[test]
    fn schemas_are_limited() {
        let mut deep = json!({});
        for _ in 0..MAX_DEPTH {
            deep = json!({ "not": deep });
        }
        let patterns: Vec<_> = (0..=MAX_PATTERNS)
            .map(|i| json!({ "pattern": format!("a{i}") }))
            .collect();
        for (extra, expected) in [
            (
                json!({ "description": "a".repeat(MAX_SIZE) }),
                "larger than",
            ),
            (deep, "deeper than"),
            (json!({ "anyOf": patterns }), "patterns"),
        ] {
            let error = check(&schema(&extra), KEYWORDS).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn configs_are_checked() {
        let schema = schema(&json!({
            "additionalProperties": false,
            "required": ["text"],
            "properties": {
                "text": { "type": "string" },
                "speed": { "type": "number", "minimum": 0, "default": 1.2 },
                "layers": { "additionalProperties": { "$ref": "#/$defs/layer" } }
            },
            // Not what the config itself has to be.
            "$defs": { "layer": { "type": "array", "items": { "required": ["depth"] } } }
        }));
        let schema = ConfigSchema::parse(&schema, KEYWORDS, |_, _| Ok(())).unwrap();
        for config in [
            json!({ "text": "a" }),
            json!({ "text": "a", "speed": 2, "layers": { "sea": [{ "depth": 1 }] } }),
        ] {
            assert_eq!(schema.validate(&config), Ok(()), "{config}");
        }

        let errors = |config: Value| -> Vec<String> {
            let errors = schema.validate(&config).unwrap_err();
            errors.iter().map(ToString::to_string).collect()
        };
        assert_eq!(errors(json!({})), ["\"text\" is a required property"]);
        let both = errors(json!({ "text": 1, "speed": "fast" }));
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(both.contains(&"`speed`: \"fast\" is not of type \"number\"".to_owned()));
        let nested = errors(json!({ "text": "a", "layers": { "a b": [{ "depth": 1 }, {}] } }));
        assert_eq!(
            nested,
            ["`layers.\"a b\"[1]`: \"depth\" is a required property"]
        );
        let unknown = errors(json!({ "text": "a", "sped\u{1b}": 1 }));
        assert!(unknown[0].contains("sped"), "{unknown:?}");
        assert!(!unknown[0].contains(char::is_control), "{unknown:?}");
        let long = errors(json!({ "text": "a", "speed": "a".repeat(1000) }));
        assert!(long[0].len() < 400, "{long:?}");
    }
}
