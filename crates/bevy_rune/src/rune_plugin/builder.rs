use super::{DirReader, ModSource, RunMode, RunePlugin, Scenes};
use bevy::asset::io::ErasedAssetReader;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Default)]
pub struct RunePluginBuilder {
    run_mode: RunMode,
    debug: bool,
    asset_dir: Option<PathBuf>,
    dir_reader: Option<Arc<DirReader>>,
    #[cfg(all(target_arch = "wasm32", feature = "render"))]
    canvas: Option<String>,
    mods: Vec<ModSource>,
    scenes: Scenes,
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

    /// Makes the readers of the assets directory and of each mod's, given their paths. When
    /// unset, they are read from the file system, or in a browser, from the site of the page.
    pub fn dir_reader(
        &mut self,
        reader: impl Fn(&Path) -> Box<dyn ErasedAssetReader> + Send + Sync + 'static,
    ) -> &mut Self {
        self.dir_reader = Some(Arc::new(reader));
        self
    }

    /// CSS selector of the canvas to draw in. When unset, one is added to the page.
    #[cfg(all(target_arch = "wasm32", feature = "render"))]
    pub fn canvas(&mut self, canvas: String) -> &mut Self {
        self.canvas = Some(canvas);
        self
    }

    /// Mods to load at startup, each from its own directory.
    pub fn mods(&mut self, mods: Vec<ModSource>) -> &mut Self {
        self.mods = mods;
        self
    }

    /// The scenes of the project. The entities of `main` are there before any mod is loaded.
    pub fn scenes(&mut self, scenes: Scenes) -> &mut Self {
        self.scenes = scenes;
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
            dir_reader: self.dir_reader.clone(),
            #[cfg(all(target_arch = "wasm32", feature = "render"))]
            canvas: self.canvas.clone(),
            mods: self.mods.clone(),
            scenes: self.scenes.clone(),
            args: self.args.clone(),
        }
    }
}
