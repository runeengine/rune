//! Spawning the entities that a project places.

#[cfg(not(target_arch = "wasm32"))]
use wasvy::runtime as wasvy_runtime;

use bevy::ecs::name::Name;
use bevy::ecs::reflect::AppTypeRegistry;
use bevy::ecs::resource::Resource;
use bevy::ecs::system::Res;
use bevy::log::error;
use bevy::math::{Quat, Vec3};
use bevy::transform::components::Transform;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use wasvy_runtime::component::insert_component;
use wasvy_runtime::prelude::RuntimeCommands;
use wasvy_runtime::serialize::CodecResource;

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
    #[serde(default)]
    rune: RuneComponents,
    #[serde(default)]
    components: BTreeMap<String, Value>,
}

/// The components that Rune has.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuneComponents {
    transform: Option<Placed>,
    sprite: Option<Shown>,
    camera: Option<Camera>,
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

    /// The first image that an entity of the scene `main` shows, if there is one: the path of an asset.
    pub fn image(&self) -> Option<&str> {
        let mut entities = self.0.get(MAIN)?.iter();
        entities.find_map(|entity| Some(entity.rune.sprite.as_ref()?.image.as_str()))
    }
}

/// Spawns the entities of the scene `main`, if there is one.
pub(crate) fn spawn_main(
    scenes: Res<Scenes>,
    mut commands: RuntimeCommands,
    types: Res<AppTypeRegistry>,
    codec: Res<CodecResource>,
) {
    for entity in scenes.0.get(MAIN).into_iter().flatten() {
        let mut spawned = commands.spawn_empty();
        if let Some(name) = &entity.name {
            spawned.insert(Name::new(name.clone()));
        }
        if let Some(placed) = &entity.rune.transform {
            spawned.insert(Transform::from(placed));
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
            if let Err(e) =
                insert_component(&mut commands, &types, &codec, id, path.to_owned(), json)
            {
                error!("an entity of the scene `{MAIN}` cannot have `{path}`: {e}");
            }
        }
    }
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
        use wasvy::runtime::component::{ComponentRef, get_component};

        let scenes = Scenes::from_json(
            r#"{
                "main": [
                    {
                        "name": "boss",
                        "rune": { "transform": { "position": [1, 2] } },
                        "components": { "rune:component/@alice/a/enemy": { "speed": 5 } }
                    },
                    { "components": { "rune:component/@alice/a/enemy": {} } }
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

        // As wasvy finds and reads them for a mod.
        let enemy = ComponentRef::new("rune:component/@alice/a/enemy", world).unwrap();
        let mut query = QueryBuilder::<FilteredEntityRef>::new(world)
            .ref_id(enemy.component_id())
            .build();
        let types = world.resource::<AppTypeRegistry>();
        let codec = world.resource::<CodecResource>();
        let read = |entity| get_component(&entity, &enemy, types, codec).unwrap();
        let mut found: Vec<Value> = query
            .iter(world)
            .map(|entity| serde_json::from_slice(&read(entity)).unwrap())
            .collect();
        found.sort_by_key(Value::to_string);
        assert_eq!(found, [json!({ "speed": 5 }), json!({})]);
    }
}
