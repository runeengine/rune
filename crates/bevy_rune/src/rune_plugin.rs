mod builder;
mod mods;

pub use builder::RunePluginBuilder;
pub use mods::ModSource;

use bevy::app::{App, Plugin, PluginGroup, ScheduleRunnerPlugin};
use bevy::asset::AssetPlugin;
use bevy::ecs::resource::Resource;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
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
    mods: Vec<ModSource>,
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
        mods::register_mod_sources(app, &self.mods);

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
                app.add_plugins(bevy::DefaultPlugins.set(asset_plugin(self.asset_dir.as_deref())));
            }
        }

        app.insert_resource(ProjectArgs(self.args.clone()));
        app.add_plugins(wasvy::prelude::ModLoaderPlugin::default());
        mods::load_mods_at_startup(app, &self.mods);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
