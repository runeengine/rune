use super::{ModSource, RunMode, RunePlugin};
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Default)]
pub struct RunePluginBuilder {
    run_mode: RunMode,
    debug: bool,
    asset_dir: Option<PathBuf>,
    mods: Vec<ModSource>,
    args: Vec<OsString>,
}

impl RunePluginBuilder {
    pub fn minimal(&mut self, minimal: bool) -> &mut Self {
        if minimal {
            self.run_mode = RunMode::Minimal
        };
        self
    }

    pub fn debug(&mut self, debug: bool) -> &mut Self {
        self.debug = debug;
        self
    }

    /// Absolute path of the assets directory. When unset, Bevy's default is used.
    pub fn asset_dir(&mut self, asset_dir: PathBuf) -> &mut Self {
        self.asset_dir = Some(asset_dir);
        self
    }

    /// Mods to load at startup, each from its own directory.
    pub fn mods(&mut self, mods: Vec<ModSource>) -> &mut Self {
        self.mods = mods;
        self
    }

    /// Arguments for the project itself, inserted as the [`ProjectArgs`](super::ProjectArgs)
    /// resource.
    pub fn args(&mut self, args: Vec<OsString>) -> &mut Self {
        self.args = args;
        self
    }

    pub fn build(&self) -> RunePlugin {
        RunePlugin {
            run_mode: self.run_mode.clone(),
            debug: self.debug,
            asset_dir: self.asset_dir.clone(),
            mods: self.mods.clone(),
            args: self.args.clone(),
        }
    }
}
