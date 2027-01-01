mod builder;
mod codec;
mod mods;
mod reader;
mod scene;

pub use builder::RunePluginBuilder;
pub use codec::RefusedImage;
pub use mods::{ModConfig, ModSource};
pub use reader::DirReader;
pub use scene::Scenes;

use bevy::app::{App, Last, Plugin, PluginGroup, ScheduleRunnerPlugin};
use bevy::asset::io::AssetSourceId;
use bevy::asset::{AssetApp, AssetPlugin, AssetServer};
use bevy::ecs::resource::Resource;
use bevy::log::{DEFAULT_FILTER, Level, LogPlugin};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// How often minimal mode runs the schedule: 60 times a second, as a display would.
const MINIMAL_FRAME_TIME: Duration = Duration::from_nanos(1_000_000_000 / 60);

#[derive(Default)]
pub struct RunePlugin {
    run_mode: RunMode,
    #[expect(
        dead_code,
        reason = "debug mode is in the front to runtime contract but does nothing yet"
    )]
    debug: bool,
    asset_dir: Option<PathBuf>,
    dir_reader: Option<Arc<DirReader>>,
    #[cfg(all(target_arch = "wasm32", feature = "window"))]
    canvas: Option<String>,
    mods: Vec<ModSource>,
    scenes: Scenes,
    args: Vec<OsString>,
}

/// The arguments given to the project after `rune run --`, as they were given.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectArgs(pub Vec<OsString>);

#[derive(Clone, Default)]
enum RunMode {
    Minimal,
    #[default]
    Normal,
}

impl RunePlugin {
    pub fn builder() -> RunePluginBuilder {
        RunePluginBuilder::default()
    }

    /// The window is the canvas, and as large as what that is in.
    #[cfg(all(target_arch = "wasm32", feature = "window"))]
    fn window_plugin(&self) -> bevy::window::WindowPlugin {
        bevy::window::WindowPlugin {
            primary_window: Some(bevy::window::Window {
                canvas: self.canvas.clone(),
                fit_canvas_to_parent: true,
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}

/// Builds an [`AssetPlugin`] that loads assets from `asset_dir`.
///
/// `asset_dir` must be absolute: Bevy joins `file_path` onto its base path
/// (`BEVY_ASSET_ROOT`, `CARGO_MANIFEST_DIR` or the executable's directory),
/// and joining an absolute path replaces that base path.
fn asset_plugin(asset_dir: Option<&Path>) -> AssetPlugin {
    match asset_dir {
        Some(dir) => AssetPlugin {
            file_path: dir.to_string_lossy().into_owned(),
            ..Default::default()
        },
        None => AssetPlugin::default(),
    }
}

impl Plugin for RunePlugin {
    fn build(&self, app: &mut App) {
        // Asset sources must be registered before `AssetPlugin` is added.
        mods::register_mod_sources(app, &self.mods, self.dir_reader.as_ref());
        if let (Some(dir), Some(reader)) = (&self.asset_dir, &self.dir_reader) {
            let source = reader::source(reader, dir.clone());
            app.register_asset_source(AssetSourceId::Default, source);
        }

        match &self.run_mode {
            RunMode::Minimal => {
                // No window: a loop runs the schedule, and assets are still needed, since
                // wasvy loads mods through the asset server.
                app.add_plugins((
                    bevy::MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(MINIMAL_FRAME_TIME)),
                    asset_plugin(self.asset_dir.as_deref()),
                ));
            }
            RunMode::Normal => {
                let plugins = bevy::DefaultPlugins
                    .set(asset_plugin(self.asset_dir.as_deref()))
                    // What Bevy says of itself is not for who runs a project. `RUST_LOG` shows it.
                    .set(LogPlugin {
                        level: Level::WARN,
                        // It only warns of how it was built.
                        filter: format!("{DEFAULT_FILTER}wasvy_runtime::plugin=error"),
                        ..Default::default()
                    });
                #[cfg(all(target_arch = "wasm32", feature = "window"))]
                let plugins = plugins.set(self.window_plugin());
                // The types of windows come with `render`, but nothing opens one then.
                #[cfg(all(feature = "render", not(feature = "window")))]
                let plugins = plugins.set(bevy::window::WindowPlugin {
                    primary_window: None,
                    exit_condition: bevy::window::ExitCondition::DontExit,
                    ..Default::default()
                });
                app.add_plugins(plugins);
                // Bevy does not, as it is generic, and mods find components only if they are registered.
                #[cfg(feature = "audio")]
                app.register_type::<bevy::audio::AudioPlayer>();
                // Without a window, whose events run the schedule, a loop does.
                #[cfg(not(feature = "window"))]
                if !app.is_plugin_added::<ScheduleRunnerPlugin>() {
                    app.add_plugins(ScheduleRunnerPlugin::run_loop(MINIMAL_FRAME_TIME));
                }
            }
        }

        app.insert_resource(ProjectArgs(self.args.clone()));
        let refused_image = matches!(self.run_mode, RunMode::Minimal).then(RefusedImage::default);
        if let Some(refused_image) = &refused_image {
            app.insert_resource(refused_image.clone())
                .add_systems(Last, codec::exit_if_refused);
        }
        let codec = codec::AssetCodec {
            server: app.world().resource::<AssetServer>().clone(),
            refused_image,
        };
        #[cfg(not(target_arch = "wasm32"))]
        app.add_plugins(wasvy::prelude::ModLoaderPlugin::default().with_codec(codec));
        // There is no wasmtime to run mods: the app adds the plugin that loads them.
        #[cfg(target_arch = "wasm32")]
        app.add_plugins(wasvy_runtime::plugin::ModRuntimePlugin::default().with_codec(codec));
        mods::load_mods_at_startup(app, &self.mods, &self.scenes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::io::{AssetReader, AssetReaderError, PathStream, Reader, VecReader};
    use bevy::ecs::reflect::{AppTypeRegistry, ReflectComponent};
    use bevy::reflect::{ReflectDeserialize, ReflectSerialize};
    use bevy::transform::components::Transform;
    use std::any::TypeId;
    use std::sync::Mutex;

    #[test]
    fn project_args_are_a_resource() {
        let args: Vec<OsString> = vec!["--level".into(), "2".into()];
        let plugin = RunePlugin::builder()
            .minimal(true)
            .args(args.clone())
            .build();
        let mut app = App::new();
        app.add_plugins(plugin);
        assert_eq!(app.world().resource::<ProjectArgs>(), &ProjectArgs(args));
    }

    /// It depends on features of Bevy, without which mods run but what they do has no effect.
    #[test]
    fn mods_can_use_components_of_bevy() {
        let mut app = App::new();
        app.add_plugins(RunePlugin::builder().minimal(true).build());
        let types = app.world().resource::<AppTypeRegistry>().read();
        let transform = types.get(TypeId::of::<Transform>()).expect("registered");
        assert!(transform.data::<ReflectComponent>().is_some());
        assert!(transform.data::<ReflectSerialize>().is_some());
        assert!(transform.data::<ReflectDeserialize>().is_some());
    }

    #[test]
    fn configs_are_components_that_mods_find_by_name() {
        use bevy::ecs::query::QueryBuilder;
        use bevy::ecs::world::FilteredEntityRef;
        use wasvy::runtime::component::{ComponentRef, get_component};
        use wasvy::runtime::serialize::CodecResource;

        let module = |name: &str, config| ModSource {
            name: name.to_owned(),
            dir: std::env::temp_dir().join(name),
            entry: "mod.wasm".into(),
            config,
        };
        let json = r#"{ "speed": 2 }"#;
        let config = ModConfig {
            name: "@alice/ui".to_owned(),
            json: json.to_owned(),
        };
        let mods = vec![module("plain", None), module("ui", Some(config))];
        let mut app = App::new();
        app.add_plugins(RunePlugin::builder().minimal(true).mods(mods).build());
        app.finish();
        app.cleanup();
        app.update();

        // As wasvy finds and reads them for a mod.
        let world = app.world_mut();
        let mut found = |name: &str| -> Vec<String> {
            let config = ComponentRef::new(&format!("rune:config/{name}"), world).unwrap();
            let mut query = QueryBuilder::<FilteredEntityRef>::new(world)
                .ref_id(config.component_id())
                .build();
            let types = world.resource::<AppTypeRegistry>();
            let codec = world.resource::<CodecResource>();
            let get = |entity| get_component(&entity, &config, types, codec).unwrap();
            query
                .iter(world)
                .map(|entity| String::from_utf8(get(entity)).unwrap())
                .collect()
        };
        assert_eq!(found("@alice/ui"), [json]);
        assert!(found("ui").is_empty() && found("plain").is_empty());
    }

    /// Reads `<dir>/<path>` as text that says both, and remembers what it was asked for.
    struct Named(PathBuf, Arc<Mutex<Vec<PathBuf>>>);

    impl AssetReader for Named {
        async fn read<'a>(&'a self, path: &'a Path) -> Result<impl Reader + 'a, AssetReaderError> {
            let path = self.0.join(path);
            let bytes = path.to_string_lossy().into_owned().into_bytes();
            self.1.lock().unwrap().push(path);
            Ok(VecReader::new(bytes))
        }

        async fn read_meta<'a>(
            &'a self,
            path: &'a Path,
        ) -> Result<impl Reader + 'a, AssetReaderError> {
            Err::<VecReader, _>(AssetReaderError::NotFound(path.to_owned()))
        }

        async fn read_directory<'a>(
            &'a self,
            path: &'a Path,
        ) -> Result<Box<PathStream>, AssetReaderError> {
            Err(AssetReaderError::NotFound(path.to_owned()))
        }

        async fn is_directory<'a>(&'a self, _path: &'a Path) -> Result<bool, AssetReaderError> {
            Ok(false)
        }
    }

    #[test]
    fn assets_and_mods_are_read_by_the_dir_reader() {
        let read = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&read);
        let plugin = RunePlugin::builder()
            .minimal(true)
            .asset_dir("assets".into())
            .mods(vec![ModSource {
                name: "ui".to_owned(),
                dir: "mods/ui".into(),
                entry: "ui.wasm".into(),
                config: None,
            }])
            .dir_reader(move |dir| Box::new(Named(dir.to_owned(), Arc::clone(&log))))
            .build();
        let mut app = App::new();
        app.add_plugins(plugin);
        app.finish();
        app.cleanup();
        // Not a component, so that it fails to load, but only after it was read.
        let server = app.world().resource::<AssetServer>().clone();
        let _asset = server.load_builder().load_untyped("note.wasm");
        let expected = [
            PathBuf::from("assets/note.wasm"),
            PathBuf::from("mods/ui/ui.wasm"),
        ];
        for _ in 0..500 {
            app.update();
            if read.lock().unwrap().len() == expected.len() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut read = read.lock().unwrap().clone();
        read.sort();
        assert_eq!(read, expected);
    }
}
