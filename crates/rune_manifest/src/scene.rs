//! What Rune has in the scenes of a project: components of its own, and what the runtime gets of a scene.

use crate::RUNTIME_NAME;
use rpak_manifest::Scene;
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
    format!("rune:component/{name}/{component}")
}

/// What the runtime gets of `scenes`, which are by their names. `mod_name` gives the own name of a mod by the alias
/// that the project has for it. Nothing else is checked.
///
/// ```json
/// {
///   "main": [
///     { "name": "boss", "rune": { "camera": {} }, "components": { "rune:component/a/b": {} } },
///     { "scene": "camp" }
///   ],
///   "camp": []
/// }
/// ```
pub fn scenes_to_json<'a>(
    scenes: &BTreeMap<String, Scene>,
    mod_name: impl Fn(&str) -> Option<&'a str>,
) -> Result<Value, String> {
    let mut all = Map::new();
    for (scene_name, scene) in scenes {
        let mut entities = Vec::new();
        for (index, entity) in scene.entities.iter().enumerate() {
            let mut components = Map::new();
            for (alias, of_mod) in &entity.mods {
                let name = mod_name(alias).ok_or_else(|| {
                    let entity = entity.describe(index);
                    format!("scene `{scene_name}`: {entity}: there is no mod `{alias}` in [mods]")
                })?;
                for (component, values) in of_mod {
                    components.insert(component_name(name, component), json!(values));
                }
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
             rune.transform = { position = [1, 2] }\nother.light = {}\n[[entity]]\nscene = 'camp'\n",
        );
        let scenes = [("main".to_owned(), scene.unwrap())].into();
        let name = |alias: &str| (alias == "foes").then_some("@alice/enemies");
        assert_eq!(
            scenes_to_json(&scenes, name).unwrap(),
            json!({ "main": [
                {
                    "name": "boss",
                    "rune": { "transform": { "position": [1, 2] } },
                    "components": { "rune:component/@alice/enemies/enemy": { "speed": 5 } }
                },
                { "scene": "camp" }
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
