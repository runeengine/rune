//! What Rune has in the scenes of a project: components of its own, and what the runtime gets of a scene.

use crate::RUNTIME_NAME;
use rpak_manifest::{Action, PartOfMod, Scene, When};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The components that Rune has, `rune.<name>` in a scene, by name, with JSON Schemas as those of mods.
pub const COMPONENTS: [(&str, &str); 3] = [
    ("camera", include_str!("components/camera.json")),
    ("sprite", include_str!("components/sprite.json")),
    ("transform", include_str!("components/transform.json")),
];

/// What the runtime calls `component` of the mod whose own name is `name`: mods find entities by it.
pub fn component_name(name: &str, component: &str) -> String {
    format!("rmod:component/{name}/{component}")
}

/// The event by which an entity with `component`, of the mod whose own name is `name`, gives `signal`.
fn signal_name(name: &str, component: &str, signal: &str) -> String {
    format!("rmod:signal/{name}/{component}/{signal}")
}

/// The event by which an entity with `component`, of the mod whose own name is `name`, is told to do `action`.
fn action_name(name: &str, component: &str, action: &str) -> String {
    format!("rmod:action/{name}/{component}/{action}")
}

/// The event by which the mod whose own name is `name` is itself told to do `action`.
fn mod_action_name(name: &str, action: &str) -> String {
    format!("rmod:action/{name}/{action}")
}

/// What the runtime gets of `scenes`, which are by their names. `mod_name` gives the own name of a mod by the alias
/// that the project has for it. Nothing else is checked.
///
/// ```json
/// {
///   "main": [
///     { "name": "boss", "rune": { "camera": {} }, "components": { "rmod:component/a/b": {} } },
///     {
///       "components": { "rmod:component/c/d": {} },
///       "on": { "rmod:signal/c/d/pressed": [
///         { "to": 0, "do": "rmod:action/a/b/open" },
///         { "do": "rmod:action/e/add" }
///       ] }
///     },
///     { "scene": "camp" }
///   ],
///   "camp": []
/// }
/// ```
///
/// `to` is the place of an entity in its scene. Without it, the action is of a whole mod.
pub fn scenes_to_json<'a>(
    scenes: &BTreeMap<String, Scene>,
    mod_name: impl Fn(&str) -> Option<&'a str>,
) -> Result<Value, String> {
    let mut all = Map::new();
    for (scene_name, scene) in scenes {
        let mut entities = Vec::new();
        for (index, entity) in scene.entities.iter().enumerate() {
            let failed = |e: String| {
                let entity = entity.describe(index);
                format!("scene `{scene_name}`: {entity}: {e}")
            };
            let mod_name = |alias: &str| {
                let missing = || failed(format!("there is no mod `{alias}` in [mods]"));
                mod_name(alias).ok_or_else(missing)
            };
            let mut components = Map::new();
            for (alias, of_mod) in &entity.mods {
                let name = mod_name(alias)?;
                for (component, values) in of_mod {
                    components.insert(component_name(name, component), json!(values));
                }
            }
            let event = |part: &PartOfMod, event_name: fn(&str, &str, &str) -> String| {
                let name = mod_name(&part.alias)?;
                Ok::<_, String>(event_name(name, &part.component, &part.name))
            };
            let mut on = Map::new();
            for When { signal, actions } in &entity.on {
                let mut list = Vec::new();
                for action in actions {
                    list.push(match action {
                        Action::OfEntity { to, action } => {
                            let to = match to {
                                Some(to) => scene
                                    .find(to)
                                    .ok_or_else(|| failed(format!("no entity is called {to:?}")))?,
                                None => index,
                            };
                            json!({ "to": to, "do": event(action, action_name)? })
                        }
                        Action::OfMod { alias, name } => {
                            json!({ "do": mod_action_name(mod_name(alias)?, name) })
                        }
                    });
                }
                on.insert(event(signal, signal_name)?, list.into());
            }
            let mut fields = Map::new();
            if let Some(name) = &entity.name {
                fields.insert("name".to_owned(), json!(name));
            }
            if let Some(scene) = &entity.scene {
                fields.insert("scene".to_owned(), json!(scene));
            }
            if let Some(own) = entity.runtimes.get(RUNTIME_NAME) {
                fields.insert("rune".to_owned(), json!(own));
            }
            if !components.is_empty() {
                fields.insert("components".to_owned(), components.into());
            }
            if !on.is_empty() {
                fields.insert("on".to_owned(), on.into());
            }
            entities.push(Value::Object(fields));
        }
        all.insert(scene_name.clone(), entities.into());
    }
    Ok(all.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_runtime_gets_scenes_without_aliases() {
        let scene = Scene::parse(
            "[[entity]]\nname = 'boss'\nmods.foes.enemy = { speed = 5 }\n\
             rune.transform = { position = [1, 2] }\nother.light = {}\n[[entity]]\nscene = 'camp'\n\
             [[entity]]\nmods.foes.drum = {}\non.mods.foes.drum.hit = [\n\
             { to = 'boss', do = 'mods.foes.enemy.wake' }, { do = 'mods.foes.drum.stop' }, { do = 'mods.foes.flee' }]\n",
        );
        let scenes = [("main".to_owned(), scene.unwrap())].into();
        let name = |alias: &str| (alias == "foes").then_some("@alice/enemies");
        assert_eq!(
            scenes_to_json(&scenes, name).unwrap(),
            json!({ "main": [
                {
                    "name": "boss",
                    "rune": { "transform": { "position": [1, 2] } },
                    "components": { "rmod:component/@alice/enemies/enemy": { "speed": 5 } }
                },
                { "scene": "camp" },
                {
                    "components": { "rmod:component/@alice/enemies/drum": {} },
                    "on": { "rmod:signal/@alice/enemies/drum/hit": [
                        { "to": 0, "do": "rmod:action/@alice/enemies/enemy/wake" },
                        { "to": 2, "do": "rmod:action/@alice/enemies/drum/stop" },
                        { "do": "rmod:action/@alice/enemies/flee" }
                    ] }
                }
            ] })
        );
        let error = scenes_to_json(&scenes, |_| None).unwrap_err();
        assert!(
            error.contains("entity 1 (\"boss\")") && error.contains("`foes`"),
            "{error}"
        );
    }

    #[test]
    fn what_rune_has_is_read_as_the_examples_write_it() {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/projects/hello_web"
        );
        let scenes = ["main", "corner"].map(|name| {
            let toml = std::fs::read_to_string(format!("{dir}/scenes/{name}.toml")).unwrap();
            Scene::parse(&toml).unwrap()
        });
        let mut used: Vec<_> = scenes
            .iter()
            .flat_map(|scene| &scene.entities)
            .filter_map(|entity| entity.runtimes.get(RUNTIME_NAME))
            .flat_map(BTreeMap::keys)
            .collect();
        used.sort();
        used.dedup();
        assert_eq!(used, COMPONENTS.map(|(name, _)| name));
    }
}
