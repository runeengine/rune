//! The schemas by which text editors complete and check the configs and scenes of a project. Files name them in
//! their first line, `#:schema`.

use rmod::embed;
use rune_manifest::{COMPONENTS, CONFIG_KEYWORDS, Manifest, RUNTIME_NAME};
use scribe::ResolvedMod;
use serde_json::{Map, Value, json};
use std::fs;
use std::io;
use std::path::Path;

/// Directory in a project of what `rune` makes for people and their editors. It can be deleted.
const DIR: &str = ".rune";
/// Directory in [`DIR`] of the schemas of configs, called `<alias>.json`.
const SCHEMAS_DIR: &str = "schemas";
/// The schema of all scenes, in [`DIR`]: a mod can have any name in [`SCHEMAS_DIR`].
const SCENE_SCHEMA: &str = "scene.schema.json";

/// The first line of the config of the mod that the project calls `alias`.
pub fn config_line(alias: &str) -> String {
    format!("#:schema ../{DIR}/{SCHEMAS_DIR}/{alias}.json\n")
}

/// Writes the schemas for the project in `project_dir`, whose manifest is `manifest`, with `mods`: a copy of that of
/// each config, since most mods are in a store, elsewhere on every machine, and one for its scenes, if it has any.
pub fn write_schemas(
    project_dir: &Path,
    manifest: &Manifest,
    mods: &[ResolvedMod],
) -> Result<(), String> {
    let dir = project_dir.join(DIR);
    for module in mods {
        if let (Some(alias), Some(schema)) = (&module.alias, &module.config_schema) {
            let schema = fs::read(schema).map_err(|e| error(schema, &e))?;
            write(&dir, &format!("{SCHEMAS_DIR}/{alias}.json"), &schema)?;
        }
    }
    if project_dir.join(rpak::SCENES_DIR).is_dir() {
        let schema = format!("{:#}\n", scene_schema(manifest, mods)?);
        write(&dir, SCENE_SCHEMA, schema.as_bytes())?;
    }
    Ok(())
}

fn error(path: &Path, e: &io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// Writes `contents` to `name` in `dir`, [`DIR`] of a project, unless it is there already.
fn write(dir: &Path, name: &str, contents: &[u8]) -> Result<(), String> {
    let path = dir.join(name);
    let parent = path.parent().expect("it is in `dir`");
    fs::create_dir_all(parent).map_err(|e| error(parent, &e))?;
    let ignore = dir.join(".gitignore");
    if !ignore.exists() {
        fs::write(&ignore, "# Made by `rune`\n*\n").map_err(|e| error(&ignore, &e))?;
    }
    if fs::read(&path).ok().as_deref() != Some(contents) {
        rune_toolchain::write_atomic(&path, contents).map_err(|e| error(&path, &e))?;
    }
    Ok(())
}

/// The JSON Schema of the scenes of a project with `mods`. It says what [reading them](crate::scenes::read) checks, but
/// not that names are there once, scenes, assets and what `to` names at all, and that actions of whole mods have no `to`.
fn scene_schema(manifest: &Manifest, mods: &[ResolvedMod]) -> Result<Value, String> {
    let in_entity = ["properties", "entity", "items", "properties"];
    // A table that has only `properties`.
    let only = |properties: Map<String, Value>| {
        json!({
            "type": "object",
            "properties": properties,
            "additionalProperties": false,
        })
    };

    // An action that is written as `path`.
    let known = |path: String, info: &rmod::ActionInfo| {
        let mut known = json!({ "const": path });
        if let Some(description) = &info.description {
            known["description"] = json!(description);
        }
        known
    };
    let mut of_mods = Map::new();
    // By alias, and the actions as they are written in `do`.
    let mut signals = Map::new();
    let mut actions = Vec::new();
    for module in mods {
        let Some(alias) = &module.alias else {
            continue;
        };
        let manifest = rmod::Manifest::from_mod_dir(&module.dir).map_err(|e| e.to_string())?;
        let mut components = Map::new();
        let mut of_components = Map::new();
        for (name, component) in &manifest.components {
            let path = module.dir.join(&component.schema);
            let schema = fs::read_to_string(&path).map_err(|e| error(&path, &e))?;
            let schema = rmod::check_component_schema(&schema, CONFIG_KEYWORDS)
                .map_err(|e| format!("invalid schema {}: {e}", path.display()))?;
            let at = ["mods", "properties", alias, "properties", name];
            components.insert(
                name.clone(),
                embed(&schema, &[&in_entity[..], &at].concat()),
            );
            if !component.signals.is_empty() {
                let list = |signal: &rmod::SignalInfo| {
                    let mut list = json!({ "$ref": "#/$defs/actions" });
                    if let Some(description) = &signal.description {
                        list["description"] = json!(description);
                    }
                    list
                };
                let lists = component.signals.iter();
                let lists = lists.map(|(signal, info)| (signal.clone(), list(info)));
                of_components.insert(name.clone(), only(lists.collect()));
            }
            for (action, info) in &component.actions {
                actions.push(known(format!("mods.{alias}.{name}.{action}"), info));
            }
        }
        for (action, info) in &manifest.actions {
            actions.push(known(format!("mods.{alias}.{action}"), info));
        }
        if !of_components.is_empty() {
            signals.insert(alias.clone(), only(of_components));
        }
        if !components.is_empty() {
            let mut schema = only(components);
            if let Some(description) = manifest.module.description {
                schema["description"] = description.into();
            }
            of_mods.insert(alias.clone(), schema);
        }
    }

    let mut of_rune = Map::new();
    for (name, schema) in COMPONENTS {
        let schema = rmod::check_component_schema(schema, CONFIG_KEYWORDS)?;
        let at = [RUNTIME_NAME, "properties", name];
        of_rune.insert(
            name.to_owned(),
            embed(&schema, &[&in_entity[..], &at].concat()),
        );
    }

    let mut entity = Map::new();
    for (runtime, _) in manifest.compat.runtimes() {
        // What others have is up to them.
        let components = json!({ "type": "object", "additionalProperties": { "type": "object" } });
        entity.insert(runtime.to_owned(), components);
    }
    entity.insert(
        "name".to_owned(),
        json!({ "type": "string", "description": "No two entities in a scene can have the same" }),
    );
    entity.insert(
        "scene".to_owned(),
        json!({ "type": "string", "description": "All that is in `scenes/<name>.toml`, placed by this entity" }),
    );
    let mut on = only(Map::from_iter([("mods".to_owned(), only(signals))]));
    on["description"] = "What happens when a component of this entity gives a signal".into();
    entity.insert("on".to_owned(), on);
    for (key, components, description) in [
        ("mods", of_mods, "Components of the mods in `rune.toml`"),
        (RUNTIME_NAME, of_rune, "Components that Rune has"),
    ] {
        let mut schema = only(components);
        schema["description"] = description.into();
        entity.insert(key.to_owned(), schema);
    }
    let mut schema = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": { "entity": { "type": "array", "description": "What is there from the start" } },
        "additionalProperties": false,
        "$defs": { "actions": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "to": { "type": "string", "description": "The name of an entity in this scene. Without it, it is this one" },
                    "do": { "description": "`mods.<mod>.<component>.<action>`, or `mods.<mod>.<action>` for one of a whole mod, without `to`" },
                },
                "required": ["do"],
                "additionalProperties": false,
            },
        } },
    });
    // `oneOf` may not be empty.
    schema["$defs"]["actions"]["items"]["properties"]["do"]["oneOf"] = match actions.is_empty() {
        true => json!([false]),
        false => actions.into(),
    };
    schema["properties"]["entity"]["items"] = only(entity);
    Ok(schema)
}
