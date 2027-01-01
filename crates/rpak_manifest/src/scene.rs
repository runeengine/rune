//! Scenes of a project: the entities it starts with, and the values of their components.

use rmod::{config_to_json, is_valid_runtime_name, item_key};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The key of the entities in a scene.
const ENTITY: &str = "entity";

/// The values of components, by whose they are, a mod or a runtime, and by the names of the components.
pub type Components = BTreeMap<String, BTreeMap<String, Map<String, Value>>>;

/// A scene, `scenes/<name>.toml`.
///
/// ```toml
/// [[entity]]
/// name = "boss"                            # optional
/// mods.enemies.enemy = { speed = 5 }       # a component of the mod `enemies` in `[mods]`
/// rune.transform = { position = [10, 0] }  # one that a runtime has
///
/// [[entity]]
/// scene = "camp"                           # all that is in `scenes/camp.toml`
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scene {
    pub entities: Vec<Entity>,
}

/// One `[[entity]]` of a [`Scene`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Entity {
    pub name: Option<String>,
    /// The name of the scene that is in it.
    pub scene: Option<String>,
    /// Those of mods, by the aliases of the mods.
    pub mods: Components,
    /// Those of runtimes, by the names of the runtimes.
    pub runtimes: Components,
}

impl Scene {
    /// Reads the scene in `toml`, or says all that is wrong with it. Whether there are such scenes, mods and
    /// components, and whether the values fit their schemas, is not checked.
    pub fn parse(toml: &str) -> Result<Self, Vec<String>> {
        let scene = config_to_json(toml).map_err(|e| vec![e])?;
        let mut errors = Vec::new();
        let mut entities = Vec::new();
        for (key, value) in into_table(scene).expect("a TOML file is a table") {
            match value {
                Value::Array(list) if key == ENTITY => entities = list,
                _ if key == ENTITY => errors.push(format!("write entities as `[[{ENTITY}]]`")),
                _ => errors.push(format!(
                    "there is no `{}`: a scene only has `[[{ENTITY}]]`",
                    item_key(&key)
                )),
            }
        }
        let mut names = BTreeSet::new();
        let mut scene = Self::default();
        for (index, value) in entities.into_iter().enumerate() {
            let mut found = Vec::new();
            let entity = Entity::read(value, &mut found);
            if let Some(name) = &entity.name
                && !names.insert(name.clone())
            {
                found.push("there is another one with this name".to_owned());
            }
            let entity_is = entity.describe(index);
            errors.extend(found.iter().map(|e| format!("{entity_is}: {e}")));
            scene.entities.push(entity);
        }
        if errors.is_empty() {
            Ok(scene)
        } else {
            Err(errors)
        }
    }
}

impl Entity {
    fn read(value: Value, errors: &mut Vec<String>) -> Self {
        let mut entity = Self::default();
        let Some(fields) = into_table(value) else {
            errors.push("it must be a table".to_owned());
            return entity;
        };
        for (key, value) in fields {
            match key.as_str() {
                "name" => match value {
                    Value::String(name) => entity.name = Some(name),
                    _ => errors.push("`name` must be a string".to_owned()),
                },
                "scene" => match value {
                    Value::String(scene) => entity.scene = Some(scene),
                    _ => errors.push("`scene` must be a string, the name of a scene".to_owned()),
                },
                "mods" => {
                    let Some(mods) = into_table(value) else {
                        errors.push("`mods` must be a table".to_owned());
                        continue;
                    };
                    for (alias, value) in mods {
                        let path = format!("mods.{}", item_key(&alias));
                        entity.mods.insert(alias, components(&path, value, errors));
                    }
                }
                _ if is_valid_runtime_name(&key) => {
                    let components = components(&key, value, errors);
                    entity.runtimes.insert(key, components);
                }
                _ => errors.push(format!("there is no `{}`", item_key(&key))),
            }
        }
        entity
    }

    /// How to say to people that it is this one, the one at `index` in its scene: `entity 3 ("boss")`.
    pub fn describe(&self, index: usize) -> String {
        let number = index + 1;
        match &self.name {
            Some(name) => format!("entity {number} ({name:?})"),
            None => format!("entity {number}"),
        }
    }
}

/// The components in `value`, which is at `path` in an entity.
fn components(
    path: &str,
    value: Value,
    errors: &mut Vec<String>,
) -> BTreeMap<String, Map<String, Value>> {
    let mut components = BTreeMap::new();
    let Some(fields) = into_table(value) else {
        errors.push(format!("`{path}` must be a table of components"));
        return components;
    };
    for (component, value) in fields {
        match into_table(value) {
            Some(values) => {
                components.insert(component, values);
            }
            None => errors.push(format!(
                "`{path}.{}` must be a table: `{{}}` if there is nothing to say",
                item_key(&component)
            )),
        }
    }
    components
}

fn into_table(value: Value) -> Option<Map<String, Value>> {
    match value {
        Value::Object(table) => Some(table),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn entities_have_the_components_of_mods_and_runtimes() {
        let scene = Scene::parse(
            "[[entity]]\nengine.camera = {}\n\
             [[entity]]\nname = 'boss'\nmods.name.enemy = { speed = 5 }\n\
             mods.name.fire = {}\nengine.transform.position = [1, 0.5]\n\
             [[entity]]\nscene = 'camp'\n[[entity]]\n",
        )
        .unwrap();
        let [camera, boss, camp, empty] = scene.entities.as_slice() else {
            panic!("{scene:?}");
        };
        assert_eq!(camera.name, None);
        assert!(camera.runtimes["engine"]["camera"].is_empty());
        assert_eq!(boss.name.as_deref(), Some("boss"));
        assert_eq!(boss.mods["name"]["enemy"]["speed"], 5);
        assert!(boss.mods["name"]["fire"].is_empty());
        assert_eq!(
            boss.runtimes["engine"]["transform"]["position"],
            json!([1, 0.5])
        );
        assert_eq!(camp.scene.as_deref(), Some("camp"));
        assert_eq!(*empty, Entity::default());
        assert_eq!(boss.describe(1), "entity 2 (\"boss\")");
        assert_eq!(Scene::parse("").unwrap(), Scene::default());
    }

    #[test]
    fn all_that_is_wrong_is_said() {
        for (toml, expected) in [
            ("a = ", &["TOML"][..]),
            ("a = 1", &["there is no `a`"]),
            ("entity = 1", &["`[[entity]]`"]),
            ("[entity]", &["`[[entity]]`"]),
            ("entity = [1]", &["entity 1: it must be a table"]),
            (
                "[[entity]]\nname = 1\nscene = {}\nmods = 2\nengine = 3\n\"a b\" = {}",
                &[
                    "`name` must",
                    "`scene` must",
                    "`mods` must",
                    "`engine` must",
                    "no `\"a b\"`",
                ],
            ),
            (
                "[[entity]]\nmods.a = 1\nmods.b.c = 1\nengine.d = 1",
                &["`mods.a` must", "`mods.b.c` must", "`engine.d` must"],
            ),
            (
                "[[entity]]\nname = 'a'\n[[entity]]\nname = 'a'",
                &["entity 2 (\"a\"): there is another"],
            ),
            ("[[entity]]\nengine.a.b = nan", &["no such number"]),
        ] {
            let errors = Scene::parse(toml).unwrap_err();
            assert_eq!(errors.len(), expected.len(), "{toml}: {errors:?}");
            for expected in expected {
                let is_said = errors.iter().any(|e| e.contains(expected));
                assert!(is_said, "{toml}: {expected} is not in {errors:?}");
            }
        }
    }
}
