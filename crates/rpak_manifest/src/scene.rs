//! Scenes of a project: the entities it starts with, and the values of their components.

use rmod::{config_to_json, is_valid_runtime_name, item_key};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// The key of the entities in a scene.
const ENTITY: &str = "entity";
/// The key of the components of mods in an entity, and before the alias in the path of what a mod has.
const MODS: &str = "mods";
/// What is wrong with `do` of an action.
const DO: &str = "`do` must be written as `mods.<mod>.<component>.<action>`, or as `mods.<mod>.<action>` for one of a \
                  whole mod";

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
///
/// [[entity]]
/// mods.ui.button = {}
/// on.mods.ui.button.pressed = [{ to = "boss", do = "mods.enemies.enemy.wake" }]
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
    /// What happens when its components give signals.
    pub on: Vec<When>,
}

/// What happens when a component of an [`Entity`] gives a signal.
#[derive(Debug, Clone, PartialEq)]
pub struct When {
    pub signal: PartOfMod,
    pub actions: Vec<Action>,
}

/// What something is told to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    OfEntity {
        /// The name of the entity, in the same scene. Without it, it is the one that gives the signal.
        to: Option<String>,
        action: PartOfMod,
    },
    /// Of a mod itself, `mods.<alias>.<name>`.
    OfMod { alias: String, name: String },
}

/// A signal or an action of a component of a mod, `mods.<alias>.<component>.<name>`.
#[derive(Debug, Clone, PartialEq)]
pub struct PartOfMod {
    pub alias: String,
    pub component: String,
    pub name: String,
}

impl fmt::Display for PartOfMod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts = [&self.alias, &self.component, &self.name].map(|part| item_key(part));
        write!(f, "{MODS}.{}", parts.join("."))
    }
}

impl Action {
    /// Reads `path`, as `do` has it, and `to`.
    fn parse(path: &str, to: Option<String>) -> Result<Self, String> {
        let [MODS, alias, rest @ ..] = &path.split('.').collect::<Vec<_>>()[..] else {
            return Err(DO.to_owned());
        };
        let alias = (*alias).to_owned();
        match rest {
            [name] if to.is_none() => Ok(Self::OfMod {
                alias,
                name: (*name).to_owned(),
            }),
            [_] => Err(format!(
                "`{path}` is for the whole mod, and not for what `to` names"
            )),
            [component, name] => {
                let action = PartOfMod {
                    alias,
                    component: (*component).to_owned(),
                    name: (*name).to_owned(),
                };
                Ok(Self::OfEntity { to, action })
            }
            _ => Err(DO.to_owned()),
        }
    }
}

impl PartOfMod {
    /// Whether `entity` has the component that it is of.
    fn is_in(&self, entity: &Entity) -> bool {
        let of_mod = entity.mods.get(&self.alias);
        of_mod.is_some_and(|components| components.contains_key(&self.component))
    }

    fn component_path(&self) -> String {
        format!(
            "{MODS}.{}.{}",
            item_key(&self.alias),
            item_key(&self.component)
        )
    }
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
        for (index, entity) in scene.entities.iter().enumerate() {
            let found = scene.check_on(entity);
            let entity_is = entity.describe(index);
            errors.extend(found.iter().map(|e| format!("{entity_is}: {e}")));
        }
        if errors.is_empty() {
            Ok(scene)
        } else {
            Err(errors)
        }
    }

    /// The place in `entities` of the one that is called `name`.
    pub fn find(&self, name: &str) -> Option<usize> {
        let mut entities = self.entities.iter();
        entities.position(|entity| entity.name.as_deref() == Some(name))
    }

    /// What is wrong with `on` of `entity`: entities that are not there, or do not have the components.
    fn check_on(&self, entity: &Entity) -> Vec<String> {
        let mut errors = Vec::new();
        for When { signal, actions } in &entity.on {
            if !signal.is_in(entity) {
                let component = signal.component_path();
                errors.push(format!("`on.{signal}`: it has no `{component}`"));
            }
            for action in actions {
                let Action::OfEntity { to, action } = action else {
                    continue;
                };
                let (target, target_is) = match to {
                    None => (entity, "it".to_owned()),
                    Some(name) => match self.find(name) {
                        Some(index) => {
                            let target = &self.entities[index];
                            (target, target.describe(index))
                        }
                        None => {
                            errors.push(format!(
                                "`on.{signal}`: no entity in this scene is called {name:?}"
                            ));
                            continue;
                        }
                    },
                };
                if !action.is_in(target) {
                    let component = action.component_path();
                    errors.push(format!("`on.{signal}`: {target_is} has no `{component}`"));
                }
            }
        }
        errors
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
                MODS => {
                    let Some(mods) = into_table(value) else {
                        errors.push("`mods` must be a table".to_owned());
                        continue;
                    };
                    for (alias, value) in mods {
                        let path = format!("mods.{}", item_key(&alias));
                        entity.mods.insert(alias, components(&path, value, errors));
                    }
                }
                "on" => read_on(value, &mut entity.on, errors),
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

/// Adds what `value`, the `on` of an entity, says to `on`.
fn read_on(value: Value, on: &mut Vec<When>, errors: &mut Vec<String>) {
    let mut table = |path: &str, value| {
        into_table(value).unwrap_or_else(|| {
            errors.push(format!("`{path}` must be a table"));
            Map::new()
        })
    };
    let mut lists = Vec::new();
    let mut unknown = Vec::new();
    for (key, value) in table("on", value) {
        if key != MODS {
            unknown.push(key);
            continue;
        }
        for (alias, value) in table("on.mods", value) {
            let path = format!("on.mods.{}", item_key(&alias));
            for (component, value) in table(&path, value) {
                let path = format!("{path}.{}", item_key(&component));
                for (name, value) in table(&path, value) {
                    let (alias, component) = (alias.clone(), component.clone());
                    lists.push((
                        PartOfMod {
                            alias,
                            component,
                            name,
                        },
                        value,
                    ));
                }
            }
        }
    }
    for key in unknown {
        errors.push(format!(
            "there is no `on.{}`, only `on.mods`",
            item_key(&key)
        ));
    }
    for (signal, value) in lists {
        let Value::Array(list) = value else {
            errors.push(format!(
                "`on.{signal}` must be a list, such as `[{{ to = \"<name>\", do = \"mods.<mod>.<component>.<action>\" }}]`"
            ));
            continue;
        };
        let actions = list.into_iter().filter_map(|value| {
            let action = read_action(value);
            action
                .map_err(|e| errors.push(format!("`on.{signal}`: {e}")))
                .ok()
        });
        let actions = actions.collect();
        on.push(When { signal, actions });
    }
}

fn read_action(value: Value) -> Result<Action, String> {
    let fields = into_table(value).ok_or("each action must be a table")?;
    let (mut to, mut path) = (None, None);
    for (key, value) in fields {
        match (key.as_str(), value) {
            ("to", Value::String(name)) => to = Some(name),
            ("to", _) => return Err("`to` must be a string, the name of an entity".to_owned()),
            ("do", Value::String(value)) => path = Some(value),
            ("do", _) => return Err(DO.to_owned()),
            _ => {
                return Err(format!(
                    "there is no `{}`, only `to` and `do`",
                    item_key(&key)
                ));
            }
        }
    }
    Action::parse(&path.ok_or("`do` is missing")?, to)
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
    fn signals_lead_to_actions() {
        let scene = Scene::parse(
            "[[entity]]\nmods.ui.button = {}\non.mods.ui.button.pressed = [\n\
             { to = 'gate', do = 'mods.castle.door.open' }, { do = 'mods.ui.button.hide' }, \
             { do = 'mods.score.add' }]\n\
             [[entity]]\nname = 'gate'\nmods.castle.door = {}\n",
        )
        .unwrap();
        let [When { signal, actions }] = scene.entities[0].on.as_slice() else {
            panic!("{scene:?}");
        };
        assert_eq!(signal.to_string(), "mods.ui.button.pressed");
        let of_entity = |to: Option<&str>, [alias, component, name]: [&str; 3]| Action::OfEntity {
            to: to.map(str::to_owned),
            action: PartOfMod {
                alias: alias.to_owned(),
                component: component.to_owned(),
                name: name.to_owned(),
            },
        };
        let add = Action::OfMod {
            alias: "score".to_owned(),
            name: "add".to_owned(),
        };
        let open = of_entity(Some("gate"), ["castle", "door", "open"]);
        let hide = of_entity(None, ["ui", "button", "hide"]);
        assert_eq!(*actions, [open, hide, add]);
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
            ("[[entity]]\non = 1", &["`on` must"]),
            (
                "[[entity]]\non.engine.a.b = []\non.mods.a = 1\non.mods.b.c = 1\non.mods.b.d.e = 1",
                &[
                    "no `on.engine`",
                    "`on.mods.a` must",
                    "`on.mods.b.c` must",
                    "`on.mods.b.d.e` must",
                ],
            ),
            (
                "[[entity]]\nmods.a.b = {}\non.mods.a.b.c = [1, {}, { do = 1 }, { do = 'a.b.c' }, \
                 { to = 1, do = 'mods.a.b.d' }, { do = 'mods.a.b.d', with = {} }, \
                 { to = 'x', do = 'mods.a.d' }, { do = 'mods.a' }, { do = 'mods.a.b.c.d' }]",
                &[
                    "`on.mods.a.b.c`: each action must",
                    "`do` is missing",
                    "`do` must be",
                    "`do` must be",
                    "`to` must",
                    "no `with`",
                    "`mods.a.d` is for the whole mod",
                    "`do` must be",
                    "`do` must be",
                ],
            ),
            (
                "[[entity]]\non.mods.a.b.c = [{ to = 'x', do = 'mods.a.b.d' }, { do = 'mods.a.b.d' }, \
                 { to = 'y', do = 'mods.a.b.d' }]\n[[entity]]\nname = 'y'",
                &[
                    "entity 1: `on.mods.a.b.c`: it has no `mods.a.b`",
                    "is called \"x\"",
                    "`on.mods.a.b.c`: it has no `mods.a.b`",
                    "entity 2 (\"y\") has no `mods.a.b`",
                ],
            ),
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
