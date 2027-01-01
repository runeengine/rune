//! Spawning the entities that a project places.

use super::connect::Connected;
use bevy::app::{App, PostUpdate};
use bevy::ecs::component::Component;
use bevy::ecs::entity::Entity;
use bevy::ecs::hierarchy::ChildOf;
use bevy::ecs::lifecycle::RemovedComponents;
use bevy::ecs::name::Name;
use bevy::ecs::query::{Changed, Without};
use bevy::ecs::reflect::{AppTypeRegistry, ReflectComponent};
use bevy::ecs::resource::Resource;
use bevy::ecs::schedule::IntoScheduleConfigs;
use bevy::ecs::system::{Commands, Query, Res, SystemParam};
use bevy::log::error;
use bevy::math::{Quat, Vec3};
use bevy::reflect::std_traits::ReflectDefault;
use bevy::reflect::{Reflect, TypePath};
use bevy::transform::TransformSystems;
use bevy::transform::components::Transform;
use mod_host::component::{self, CodecResource};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The scene that is there from the start.
const MAIN: &str = "main";

/// Bevy's components, which mods find by these names. Not by their types, which are only there with `render`.
const CAMERA: &str = "bevy_camera::components::Camera2d";
const SPRITE: &str = "bevy_sprite::sprite::Sprite";

/// The scenes of a project, by name.
///
/// An entity has the components of mods under the names that these ask for, without a Rust type behind them.
/// Whether their values fit is not checked: whoever resolves the mods does that.
#[derive(Resource, Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Scenes(BTreeMap<String, Vec<SceneEntity>>);

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneEntity {
    name: Option<String>,
    /// The name of the one that is in it.
    scene: Option<String>,
    #[serde(default)]
    rune: RuneComponents,
    #[serde(default)]
    components: BTreeMap<String, Value>,
    /// What happens when it gives a signal, by the event of that.
    #[serde(default)]
    on: BTreeMap<String, Vec<SceneAction>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct SceneAction {
    /// The place in the scene of the entity that is told to do it, if that is another one.
    to: Option<usize>,
    /// The event of the action.
    r#do: String,
}

/// The components that Rune has.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuneComponents {
    transform: Option<Placed>,
    sprite: Option<Shown>,
    camera: Option<Camera>,
}

/// Gives its entity what is in a scene, as children. Mods find, read, change and spawn it as `rune:scene`, like a
/// component of Bevy.
#[derive(Component, Reflect, Debug, Clone, Default, PartialEq)]
#[reflect(Component, Default, type_path = false)]
// Without these, children are not placed by their parent, nor hidden with it.
#[require(Transform)]
#[cfg_attr(feature = "render", require(bevy::camera::visibility::Visibility))]
pub(crate) struct InScene {
    name: String,
}

impl TypePath for InScene {
    fn type_path() -> &'static str {
        "rune:scene"
    }

    fn short_type_path() -> &'static str {
        Self::type_path()
    }

    /// Reading one from JSON takes it.
    fn type_ident() -> Option<&'static str> {
        Some(Self::type_path())
    }
}

/// What an entity was given for its [`InScene`].
#[derive(Component)]
pub(crate) struct Contents {
    scene: String,
    entities: Vec<Entity>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Placed {
    position: Option<Numbers>,
    /// Degrees, counterclockwise.
    #[serde(default)]
    rotation: f32,
    scale: Option<Scale>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shown {
    image: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Camera {}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(untagged)]
enum Numbers {
    Two([f32; 2]),
    Three([f32; 3]),
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(untagged)]
enum Scale {
    All(f32),
    Each(Numbers),
}

impl Numbers {
    /// With `z` for the third, if there are only two.
    fn or_z(self, z: f32) -> Vec3 {
        match self {
            Self::Two([x, y]) => Vec3::new(x, y, z),
            Self::Three(numbers) => numbers.into(),
        }
    }
}

impl From<&Placed> for Transform {
    fn from(placed: &Placed) -> Self {
        Self {
            translation: placed.position.map_or(Vec3::ZERO, |p| p.or_z(0.0)),
            rotation: Quat::from_rotation_z(placed.rotation.to_radians()),
            scale: match placed.scale {
                Some(Scale::All(scale)) => Vec3::splat(scale),
                Some(Scale::Each(scales)) => scales.or_z(1.0),
                None => Vec3::ONE,
            },
        }
    }
}

impl Scenes {
    /// Reads them as the front to runtime contract has them (`rune_toolchain::ModList`).
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| format!("invalid scenes: {e}"))
    }

    /// The first image that is shown from the start, in the scene `main` or those in it, if there is one: the path
    /// of an asset.
    pub fn image(&self) -> Option<&str> {
        let mut seen = BTreeSet::new();
        let mut next = vec![MAIN];
        while let Some(name) = next.pop() {
            if !seen.insert(name) {
                continue;
            }
            for entity in self.0.get(name).into_iter().flatten() {
                if let Some(sprite) = &entity.rune.sprite {
                    return Some(&sprite.image);
                }
                next.extend(entity.scene.as_deref());
            }
        }
        None
    }
}

/// Lets mods use [`InScene`], also to show a scene while the project runs.
pub(crate) fn add_scenes(app: &mut App, scenes: &Scenes) {
    app.insert_resource(scenes.clone())
        .register_type::<InScene>()
        .add_systems(
            PostUpdate,
            follow_scenes.before(TransformSystems::Propagate),
        );
    let entities = scenes.0.values().flatten();
    let signals: BTreeSet<_> = entities.flat_map(|entity| entity.on.keys()).collect();
    super::connect::add_connections(app, signals);
}

/// Spawns the entities of the scene `main`, if there is one, with those of the scenes in it.
pub(crate) fn spawn_main(mut spawner: Spawner) {
    let scenes = spawner.scenes.clone();
    if scenes.0.contains_key(MAIN) {
        spawner.spawn(&scenes, None, &mut vec![MAIN]);
    }
}

/// Gives entities what is in the scene that they now name, in place of what they had.
pub(crate) fn follow_scenes(
    changed: Query<(Entity, &InScene, Option<&Contents>), Changed<InScene>>,
    mut removed: RemovedComponents<InScene>,
    left: Query<&Contents, Without<InScene>>,
    mut spawner: Spawner,
) {
    for (entity, scene, contents) in changed {
        // It also counts as changed if a mod wrote the same again.
        if contents.is_some_and(|contents| contents.scene == scene.name) {
            continue;
        }
        spawner.despawn(contents);
        let scenes = spawner.scenes.clone();
        spawner.fill(&scenes, entity, &scene.name, &mut Vec::new());
    }
    for entity in removed.read() {
        if let Ok(contents) = left.get(entity) {
            spawner.despawn(Some(contents));
            spawner.commands.entity(entity).remove::<Contents>();
        }
    }
}

/// Spawns what is in scenes.
#[derive(SystemParam)]
pub(crate) struct Spawner<'w, 's> {
    scenes: Res<'w, Scenes>,
    commands: Commands<'w, 's>,
    types: Res<'w, AppTypeRegistry>,
    codec: Res<'w, CodecResource>,
}

impl Spawner<'_, '_> {
    /// Spawns what is in the scene `name` as children of `entity`. `around` are the scenes that it is in.
    fn fill<'a>(
        &mut self,
        scenes: &'a Scenes,
        entity: Entity,
        name: &'a str,
        around: &mut Vec<&'a str>,
    ) {
        let entities = if !scenes.0.contains_key(name) {
            error!("there is no scene `{name}`");
            Vec::new()
        } else if around.contains(&name) {
            // `rune` refuses it, but it would never end if something else made the scenes.
            error!("the scene `{name}` is in itself");
            Vec::new()
        } else {
            around.push(name);
            let entities = self.spawn(scenes, Some(entity), around);
            around.pop();
            entities
        };
        let scene = name.to_owned();
        let contents = Contents { scene, entities };
        self.commands.entity(entity).insert(contents);
    }

    /// Spawns the entities of the last scene of `around`, which is there, as children of `parent` if there is one.
    fn spawn<'a>(
        &mut self,
        scenes: &'a Scenes,
        parent: Option<Entity>,
        around: &mut Vec<&'a str>,
    ) -> Vec<Entity> {
        let name = *around.last().expect("there is one");
        let of_scene = &scenes.0[name];
        let entities: Vec<_> = of_scene
            .iter()
            .map(|entity| {
                let id = self.spawn_entity(name, entity, parent);
                if let Some(scene) = &entity.scene {
                    self.fill(scenes, id, scene, around);
                }
                id
            })
            .collect();
        // Once all are there, since any can be told to do something.
        for (entity, id) in of_scene.iter().zip(&entities) {
            if !entity.on.is_empty() {
                let connected = connected(entity, *id, &entities);
                self.commands.entity(*id).insert(connected);
            }
        }
        entities
    }

    /// Spawns `entity` of the scene `scene`, without what is in the one that it names.
    fn spawn_entity(
        &mut self,
        scene: &str,
        entity: &SceneEntity,
        parent: Option<Entity>,
    ) -> Entity {
        let mut spawned = self.commands.spawn_empty();
        if let Some(parent) = parent {
            spawned.insert(ChildOf(parent));
        }
        if let Some(name) = &entity.name {
            spawned.insert(Name::new(name.clone()));
        }
        if let Some(placed) = &entity.rune.transform {
            spawned.insert(Transform::from(placed));
        }
        if let Some(name) = entity.scene.clone() {
            spawned.insert(InScene { name });
        }
        let id = spawned.id();
        let sprite = entity.rune.sprite.as_ref();
        let sprite = sprite.map(|s| (SPRITE, json!({ "image": { "Path": s.image } })));
        let camera = entity.rune.camera.as_ref().map(|_| (CAMERA, json!({})));
        let own = sprite.into_iter().chain(camera);
        let of_mods = entity.components.iter();
        let of_mods = of_mods.map(|(path, value)| (path.as_str(), value.clone()));
        for (path, value) in own.chain(of_mods) {
            let json = value.to_string().into_bytes();
            let (commands, types) = (&mut self.commands, &self.types);
            if let Err(e) = component::insert(commands, types, &self.codec, id, path, json) {
                error!("an entity of the scene `{scene}` cannot have `{path}`: {e}");
            }
        }
        id
    }

    fn despawn(&mut self, contents: Option<&Contents>) {
        for entity in contents.iter().flat_map(|contents| &contents.entities) {
            // A mod may have done so already.
            self.commands.entity(*entity).try_despawn();
        }
    }
}

/// What `entity`, which is spawned as `id`, is joined to, if `entities` are those of its scene.
fn connected(entity: &SceneEntity, id: Entity, entities: &[Entity]) -> Connected {
    let mut connected = Connected::default();
    for (signal, actions) in &entity.on {
        for SceneAction { to, r#do } in actions {
            let to = to.map_or(Some(&id), |index| entities.get(index));
            match to {
                Some(to) => connected.add(signal, *to, r#do),
                None => error!("`{signal}` leads to an entity that is not in its scene"),
            }
        }
    }
    connected
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RunePlugin;
    use bevy::app::App;
    use std::f32::consts::FRAC_PI_2;

    fn placed(json: Value) -> Transform {
        Transform::from(&serde_json::from_value::<Placed>(json).unwrap())
    }

    #[test]
    fn a_transform_is_as_in_two_dimensions() {
        assert_eq!(placed(json!({})), Transform::IDENTITY);
        let flat = placed(json!({ "position": [1, 2.5], "rotation": 90, "scale": [2, 3] }));
        assert_eq!(flat.translation, Vec3::new(1.0, 2.5, 0.0));
        assert!(
            flat.rotation
                .angle_between(Quat::from_rotation_z(FRAC_PI_2))
                < 1e-3
        );
        assert_eq!(flat.scale, Vec3::new(2.0, 3.0, 1.0));
        let deep = placed(json!({ "position": [1, 2, 3], "scale": [2, 3, 4] }));
        assert_eq!(deep.translation, Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(deep.scale, Vec3::new(2.0, 3.0, 4.0));
        assert_eq!(placed(json!({ "scale": 2 })).scale, Vec3::splat(2.0));
    }

    /// Else a scene would silently have less than it says.
    #[test]
    fn what_is_not_known_is_refused() {
        for json in [
            "[]",
            r#"{ "main": [{ "parent": "a" }] }"#,
            r#"{ "main": [{ "rune": { "light": {} } }] }"#,
            r#"{ "main": [{ "rune": { "camera": { "zoom": 2 } } }] }"#,
            r#"{ "main": [{ "rune": { "transform": { "position": [1] } } }] }"#,
        ] {
            assert!(Scenes::from_json(json).is_err(), "{json}");
        }
    }

    #[test]
    fn the_entities_of_main_are_there_from_the_start() {
        use bevy::ecs::world::FilteredEntityRef;
        use bevy::prelude::QueryBuilder;
        use mod_host::component::ComponentRef;

        let scenes = Scenes::from_json(
            r#"{
                "main": [
                    {
                        "name": "boss",
                        "rune": { "transform": { "position": [1, 2] } },
                        "components": { "rmod:component/@alice/a/enemy": { "speed": 5 } }
                    },
                    { "components": { "rmod:component/@alice/a/enemy": {} } }
                ],
                "other": [{ "name": "not there" }]
            }"#,
        )
        .unwrap();
        let mut app = App::new();
        app.add_plugins(RunePlugin::builder().minimal(true).scenes(scenes).build());
        app.finish();
        app.cleanup();
        app.update();

        let world = app.world_mut();
        let mut named = world.query::<(&Name, &Transform)>();
        let named: Vec<_> = named.iter(world).collect();
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].0.as_str(), "boss");
        assert_eq!(named[0].1.translation, Vec3::new(1.0, 2.0, 0.0));

        // As `mod_host` finds and reads them for a mod.
        let enemy = ComponentRef::new(world, "rmod:component/@alice/a/enemy").unwrap();
        let mut query = QueryBuilder::<FilteredEntityRef>::new(world)
            .ref_id(enemy.id())
            .build();
        let types = world.resource::<AppTypeRegistry>();
        let codec = world.resource::<CodecResource>();
        let read = |entity| enemy.get(&entity, types, codec).unwrap();
        let mut found: Vec<Value> = query
            .iter(world)
            .map(|entity| serde_json::from_slice(&read(entity)).unwrap())
            .collect();
        found.sort_by_key(Value::to_string);
        assert_eq!(found, [json!({ "speed": 5 }), json!({})]);
    }
    /// An app in minimal mode with the scenes in `json`, started.
    fn started(json: &Value) -> App {
        let scenes = Scenes::from_json(&json.to_string()).unwrap();
        let mut app = App::new();
        app.add_plugins(RunePlugin::builder().minimal(true).scenes(scenes).build());
        app.finish();
        app.cleanup();
        app.update();
        app
    }

    /// The names of all entities, each after those that it is in, in order.
    fn names(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        let mut named = world.query::<(Entity, &Name)>();
        let path = |entity| {
            let mut path = Vec::new();
            let mut next = Some(entity);
            while let Some(entity) = next {
                path.extend(world.get::<Name>(entity).map(Name::as_str));
                next = world.get::<ChildOf>(entity).map(ChildOf::parent);
            }
            path.reverse();
            path.join("/")
        };
        let found: Vec<_> = named
            .query(world)
            .iter()
            .map(|(entity, _)| entity)
            .collect();
        let mut names: Vec<_> = found.into_iter().map(path).collect();
        names.sort();
        names
    }

    /// Gives `entity` a component as `mod_host` does for a mod.
    fn insert(app: &mut App, entity: Entity, value: &Value) {
        use bevy::ecs::system::RunSystemOnce;
        let json = value.to_string().into_bytes();
        let run = move |mut commands: Commands,
                        types: Res<AppTypeRegistry>,
                        codec: Res<CodecResource>| {
            let json = json.clone();
            component::insert(&mut commands, &types, &codec, entity, "rune:scene", json).unwrap();
        };
        app.world_mut().run_system_once(run).unwrap();
    }

    #[test]
    fn scenes_can_be_in_scenes() {
        let camp = |name: &str, x: i32| {
            let rune = json!({ "transform": { "position": [x, 0] } });
            json!({ "name": name, "scene": "camp", "rune": rune })
        };
        let mut app = started(&json!({
            "main": [camp("a", 1), camp("b", 2), { "name": "c" }],
            "camp": [{ "name": "tent", "scene": "tent" }, { "name": "fire" }],
            "tent": [{ "name": "bed" }],
            "other": [{ "name": "not there" }],
        }));
        let expected = [
            "a",
            "a/fire",
            "a/tent",
            "a/tent/bed",
            "b",
            "b/fire",
            "b/tent",
            "b/tent/bed",
            "c",
        ];
        assert_eq!(names(&mut app), expected);
        app.update();
        assert_eq!(names(&mut app), expected);
    }

    #[test]
    fn mods_show_and_change_scenes() {
        let mut app = started(&json!({
            "one": [{ "name": "1", "scene": "deep" }],
            "two": [{ "name": "2" }],
            "deep": [{ "name": "deep" }],
        }));
        assert!(names(&mut app).is_empty());
        let level = app.world_mut().spawn(Name::new("level")).id();
        insert(&mut app, level, &json!({ "name": "one" }));
        app.update();
        assert_eq!(names(&mut app), ["level", "level/1", "level/1/deep"]);
        assert!(app.world().get::<Transform>(level).is_some());

        // Writing the same changes nothing, such as what was spawned before.
        let mut children = app.world_mut().query::<(Entity, &ChildOf)>();
        let before: Vec<_> = children.iter(app.world()).map(|(e, _)| e).collect();
        insert(&mut app, level, &json!({ "name": "one" }));
        app.update();
        let after: Vec<_> = children.iter(app.world()).map(|(e, _)| e).collect();
        assert_eq!(before, after);

        // As with `set` of mods, which writes to the component that is there. What else is in it stays.
        app.world_mut().spawn((Name::new("own"), ChildOf(level)));
        app.world_mut().get_mut::<InScene>(level).unwrap().name = "two".to_owned();
        app.update();
        assert_eq!(names(&mut app), ["level", "level/2", "level/own"]);

        insert(&mut app, level, &json!({ "name": "three" }));
        app.update();
        assert_eq!(names(&mut app), ["level", "level/own"]);

        insert(&mut app, level, &json!({ "name": "two" }));
        app.update();
        app.world_mut().entity_mut(level).remove::<InScene>();
        app.update();
        assert_eq!(names(&mut app), ["level", "level/own"]);

        insert(&mut app, level, &json!({ "name": "one" }));
        app.update();
        app.world_mut().entity_mut(level).despawn();
        app.update();
        assert!(names(&mut app).is_empty());
    }

    #[test]
    fn a_scene_in_itself_ends() {
        let mut app = started(&json!({
            "main": [{ "name": "a", "scene": "b" }],
            "b": [{ "name": "b", "scene": "main" }],
        }));
        assert_eq!(names(&mut app), ["a", "a/b"]);
    }

    #[test]
    fn images_are_found_in_the_scenes_of_main() {
        let image = |main: Value| {
            let sprite = json!([{ "rune": { "sprite": { "image": "a.png" } } }]);
            let back = json!([{ "scene": "main" }]);
            let scenes = json!({ "main": main, "sprite": sprite, "back": back }).to_string();
            let scenes = Scenes::from_json(&scenes).unwrap();
            scenes.image().map(str::to_owned)
        };
        let scene = |name: &str| json!({ "scene": name });
        assert_eq!(image(json!([scene("back")])), None);
        assert_eq!(
            image(json!([scene("back"), scene("sprite")])).unwrap(),
            "a.png"
        );
    }
}
