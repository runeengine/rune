//! How components pass between mods and Bevy: as JSON, in which an asset is its path.

#[cfg(not(target_arch = "wasm32"))]
use wasvy::runtime as wasvy_runtime;

use bevy::asset::{
    AssetServer, EphemeralHandleBehavior, HandleDeserializeProcessor, HandleSerializeProcessor,
};
use bevy::reflect::serde::{TypedReflectDeserializer, TypedReflectSerializer};
use bevy::reflect::{PartialReflect, TypeRegistration, TypeRegistry};
use serde::de::DeserializeSeed;
use wasvy_runtime::serialize::{JsonCodec, WasvyCodec};

/// wasvy's [`JsonCodec`], but for the handles of assets. Those are `{ "Path": "player.png" }`, a path
/// in the assets of the project, which starts loading when a mod gives it. So a mod can make a
/// `Sprite` with the image that its config names.
///
/// Only of types of assets that are registered for reflection, such as `Image`.
pub(crate) struct AssetCodec(pub AssetServer);

impl WasvyCodec for AssetCodec {
    /// Fails for a handle of what was not loaded from a file, since a mod that sets the component
    /// again would lose it.
    fn encode_reflect(
        &self,
        reflect: &dyn PartialReflect,
        registry: &TypeRegistry,
    ) -> anyhow::Result<Vec<u8>> {
        let handles = HandleSerializeProcessor {
            ephemeral_handle_behavior: EphemeralHandleBehavior::Error,
        };
        let serializer = TypedReflectSerializer::with_processor(reflect, registry, &handles);
        Ok(serde_json::to_vec(&serializer)?)
    }

    fn decode_reflect(
        &self,
        bytes: &[u8],
        registration: &TypeRegistration,
        registry: &TypeRegistry,
    ) -> anyhow::Result<Box<dyn PartialReflect>> {
        let mut server = &self.0;
        let mut handles = HandleDeserializeProcessor {
            load_from_path: &mut server,
        };
        let deserializer =
            TypedReflectDeserializer::with_processor(registration, registry, &mut handles);
        let mut json = serde_json::Deserializer::from_slice(bytes);
        Ok(deserializer.deserialize(&mut json)?)
    }

    /// Without assets: no method of Bevy that mods can call takes any.
    fn decode_reflect_args(
        &self,
        params: &[u8],
        type_path: &[&str],
        registry: &TypeRegistry,
    ) -> anyhow::Result<Vec<Option<Box<dyn PartialReflect>>>> {
        JsonCodec.decode_reflect_args(params, type_path, registry)
    }

    fn get_type(&self) -> String {
        JsonCodec.get_type()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use crate::RunePlugin;
    use bevy::app::App;
    use bevy::asset::{Asset, AssetApp, Assets, Handle};
    use bevy::ecs::component::Component;
    use bevy::ecs::reflect::{AppTypeRegistry, ReflectComponent};
    use bevy::ecs::system::{Res, RunSystemOnce};
    use bevy::ecs::world::{FilteredEntityMut, FilteredEntityRef};
    use bevy::prelude::{Entity, QueryBuilder, ReflectDefault};
    use bevy::reflect::{Reflect, TypePath};
    use serde_json::{Value, json};
    use wasvy::prelude::RuntimeCommands;
    use wasvy::runtime::component::{ComponentRef, get_component, insert_component, set_component};
    use wasvy::runtime::serialize::CodecResource;

    #[derive(Asset, Reflect, Default)]
    struct Picture;

    /// Like a `Sprite`, which is there only with `render`.
    #[derive(Component, Reflect, Default)]
    #[reflect(Component, Default)]
    struct Shown {
        image: Handle<Picture>,
        size: u32,
    }

    fn app() -> App {
        let mut app = App::new();
        app.add_plugins(RunePlugin::builder().minimal(true).build())
            .init_asset::<Picture>()
            .register_asset_reflect::<Picture>()
            .register_type::<Shown>();
        app
    }

    /// Spawns an entity with the component `path` as a mod would.
    fn spawn(app: &mut App, path: &str, value: Value) -> Entity {
        let path = path.to_owned();
        let spawn = move |mut commands: RuntimeCommands,
                          types: Res<AppTypeRegistry>,
                          codec: Res<CodecResource>| {
            let entity = commands.spawn_empty().id();
            let json = value.to_string().into_bytes();
            insert_component(&mut commands, &types, &codec, entity, path.clone(), json).unwrap();
            entity
        };
        let entity = app.world_mut().run_system_once(spawn).unwrap();
        app.world_mut().flush();
        entity
    }

    fn get(app: &mut App, entity: Entity) -> anyhow::Result<Value> {
        let world = app.world_mut();
        let shown = ComponentRef::new(Shown::type_path(), world)?;
        let mut query = QueryBuilder::<FilteredEntityRef>::new(world)
            .ref_id(shown.component_id())
            .build();
        let types = world.resource::<AppTypeRegistry>().clone();
        let codec = world.resource::<CodecResource>();
        let json = get_component(&query.get(world, entity)?, &shown, &types, codec)?;
        Ok(serde_json::from_slice(&json)?)
    }

    fn set(app: &mut App, entity: Entity, value: &Value) {
        let world = app.world_mut();
        let shown = ComponentRef::new(Shown::type_path(), world).unwrap();
        let mut query = QueryBuilder::<FilteredEntityMut>::new(world)
            .mut_id(shown.component_id())
            .build();
        let types = world.resource::<AppTypeRegistry>().clone();
        world.resource_scope(|world, codec: bevy::prelude::Mut<CodecResource>| {
            let mut entity = query.get_mut(world, entity).unwrap();
            let json = value.to_string().into_bytes();
            set_component(&mut entity, &shown, json, &types, &codec).unwrap();
        });
    }

    fn path(app: &App, entity: Entity) -> String {
        let shown = app.world().get::<Shown>(entity).unwrap();
        shown.image.path().unwrap().to_string()
    }

    #[test]
    fn mods_name_assets_by_path() {
        let mut app = app();
        // What is left out is as by default.
        let entity = spawn(
            &mut app,
            Shown::type_path(),
            json!({ "image": { "Path": "img/a.png" } }),
        );
        assert_eq!(path(&app, entity), "img/a.png");
        let shown = get(&mut app, entity).unwrap();
        assert_eq!(
            shown,
            json!({ "image": { "Path": "img/a.png" }, "size": 0 })
        );

        // Given back as it is, it stays the same asset.
        let image = |app: &App| app.world().get::<Shown>(entity).unwrap().image.clone();
        let before = image(&app);
        set(&mut app, entity, &shown);
        assert_eq!(image(&app), before);
        let other = json!({ "image": { "Path": "b.png" }, "size": 2 });
        set(&mut app, entity, &other);
        assert_eq!(path(&app, entity), "b.png");
        assert_eq!(get(&mut app, entity).unwrap(), other);
    }

    /// With the types of Bevy, and a file.
    #[cfg(all(feature = "image_formats", feature = "render"))]
    #[test]
    fn a_sprite_loads_the_image_it_names() {
        use bevy::image::{CompressedImageFormats, Image, ImageLoader, ImagePlugin};
        use bevy::sprite::Sprite;

        let assets = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/projects/hello_web/assets"
        );
        let mut app = App::new();
        let plugin = RunePlugin::builder()
            .minimal(true)
            .asset_dir(std::path::absolute(assets).unwrap())
            .build();
        app.add_plugins((plugin, ImagePlugin::default()));
        // What renders does this, once it knows the GPU.
        app.register_asset_loader(ImageLoader::new(CompressedImageFormats::NONE));
        app.finish();
        app.cleanup();
        let sprite = json!({ "image": { "Path": "mark.png" } });
        let entity = spawn(&mut app, Sprite::type_path(), sprite);
        let image = app.world().get::<Sprite>(entity).unwrap().image.clone();
        for _ in 0..500 {
            app.update();
            if app.world().resource::<Assets<Image>>().contains(&image) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let image = app.world().resource::<Assets<Image>>().get(&image);
        assert_eq!(image.expect("it was loaded").width(), 128);
    }

    #[test]
    fn components_without_an_asset_pass_too() {
        let mut app = app();
        let entity = spawn(&mut app, Shown::type_path(), json!({ "size": 3 }));
        let shown = get(&mut app, entity).unwrap();
        assert_eq!(shown["size"], 3);
        set(&mut app, entity, &shown);
        let shown = app.world().get::<Shown>(entity).unwrap();
        assert_eq!(shown.image, Handle::default());
    }

    #[test]
    fn assets_of_no_file_are_not_lost_without_a_word() {
        let mut app = app();
        let image = app
            .world_mut()
            .resource_mut::<Assets<Picture>>()
            .add(Picture);
        let entity = app.world_mut().spawn(Shown { image, size: 1 }).id();
        assert!(get(&mut app, entity).is_err());
    }
}
