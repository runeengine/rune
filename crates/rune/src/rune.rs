use bevy::app::{App, AppExit};
use bevy::asset::io::ErasedAssetReader;
use bevy_rune::{DirReader, ModSource, RefusedImage, RunePlugin, Scenes};
use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Name of the project manifest inside a project directory.
const MANIFEST_FILE_NAME: &str = "rune.toml";

/// Name of the assets directory inside a project directory.
const ASSETS_DIR: &str = "assets";

#[derive(Default)]
pub struct Rune {
    run_options: RunOptions,
    dir_reader: Option<Arc<DirReader>>,
    #[cfg(all(target_arch = "wasm32", feature = "render"))]
    canvas: Option<String>,
}

impl Rune {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_options(mut self, run_options: RunOptions) -> Self {
        self.run_options = run_options;
        self
    }

    /// Reads the assets directory and each mod's with what `reader` makes for its path, instead of
    /// from the file system, which a browser does not have.
    ///
    /// The paths are as in the options: relative ones stay so. What is missing is only found
    /// when it is read.
    pub fn with_dir_reader(
        mut self,
        reader: impl Fn(&Path) -> Box<dyn ErasedAssetReader> + Send + Sync + 'static,
    ) -> Self {
        self.dir_reader = Some(Arc::new(reader));
        self
    }

    /// Draws in the canvas that `canvas`, a CSS selector, matches. By default, one is added to the
    /// page.
    #[cfg(all(target_arch = "wasm32", feature = "render"))]
    pub fn with_canvas(mut self, canvas: impl Into<String>) -> Self {
        self.canvas = Some(canvas.into());
        self
    }

    /// Runs the project, with the mods in its options.
    ///
    /// Nothing is resolved here: whoever runs the project, such as the `rune` front through
    /// `rune-rt`, resolves its mods first and passes them in [`RunOptions::mods`]. Fails before
    /// the app starts if the project directory has no `rune.toml`, or if a mod's entry
    /// component is not there: a mod that fails to load once the app runs is only logged,
    /// and minimal mode has no log, so the app would run on without it.
    ///
    /// In minimal mode, images are an error, as it shows none: before the app starts if the scene `main` has one, or
    /// once a mod gives one to a component, which ends the app.
    pub fn run(&self) -> Result<AppExit, RunError> {
        let mut app = self.app()?;
        let refused = app.world().get_resource::<RefusedImage>().cloned();
        let exit = app.run();
        match refused.as_ref().and_then(RefusedImage::path) {
            Some(image) => Err(RunError::ImageInMinimal(image.to_owned())),
            None => Ok(exit),
        }
    }

    /// The app that [`run`](Self::run) runs, to add to it first. In a browser, that has to be a
    /// plugin that loads mods.
    pub fn app(&self) -> Result<App, RunError> {
        let project_dir = match self.dir_reader {
            Some(_) => self.run_options.project_dir.clone(),
            None => self.find_project()?,
        };
        if let Some(image) = self.run_options.scenes.image()
            && self.run_options.minimal
        {
            return Err(RunError::ImageInMinimal(image.to_owned()));
        }
        let mut plugin = RunePlugin::builder();
        plugin
            .minimal(self.run_options.minimal)
            .debug(self.run_options.debug)
            .args(self.run_options.args.clone())
            .asset_dir(project_dir.join(ASSETS_DIR))
            .mods(self.run_options.mods.clone())
            .scenes(self.run_options.scenes.clone());
        if let Some(reader) = self.dir_reader.clone() {
            plugin.dir_reader(move |dir| reader(dir));
        }
        #[cfg(all(target_arch = "wasm32", feature = "render"))]
        if let Some(canvas) = self.canvas.clone() {
            plugin.canvas(canvas);
        }

        let mut app = App::new();
        app.add_plugins(plugin.build());
        Ok(app)
    }

    /// The absolute path of the project directory, once it and its mods are known to be there.
    fn find_project(&self) -> Result<PathBuf, RunError> {
        let project_dir = &self.run_options.project_dir;
        // Resolve relative paths against the current directory so that Bevy does not
        // resolve them against `CARGO_MANIFEST_DIR` or the executable's directory.
        let project_dir = std::path::absolute(project_dir).unwrap_or_else(|_| project_dir.clone());
        if !project_dir.join(MANIFEST_FILE_NAME).is_file() {
            return Err(RunError::NotAProject(project_dir));
        }
        for module in &self.run_options.mods {
            let entry = module.dir.join(&module.entry);
            if !entry.is_file() {
                return Err(RunError::MissingModEntry {
                    name: module.name.clone(),
                    entry,
                });
            }
        }
        Ok(project_dir)
    }
}

pub struct RunOptions {
    /// Project directory to run. Relative paths are resolved against the current directory.
    pub project_dir: PathBuf,
    pub minimal: bool,
    pub debug: bool,
    /// Arguments for the project itself (`rune run -- ...`), available to it as the
    /// [`ProjectArgs`](bevy_rune::ProjectArgs) resource.
    pub args: Vec<OsString>,
    /// The project's mods, resolved, in the order they are loaded.
    pub mods: Vec<ModSource>,
    /// The scenes of the project. The entities of `main` are there before any mod is loaded.
    pub scenes: Scenes,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            project_dir: PathBuf::from("."),
            minimal: false,
            debug: false,
            args: Vec::new(),
            mods: Vec::new(),
            scenes: Scenes::default(),
        }
    }
}

/// Error returned when a project cannot be started.
#[derive(Debug)]
pub enum RunError {
    /// The project directory has no `rune.toml`.
    NotAProject(PathBuf),
    /// A mod's entry component is not a file.
    MissingModEntry {
        /// Name of the mod.
        name: String,
        /// Path of the entry, in the mod directory.
        entry: PathBuf,
    },
    /// The scene `main` or a mod shows this image, an asset, in minimal mode.
    ImageInMinimal(String),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAProject(dir) => write!(
                f,
                "{} is not a Rune project: it has no {MANIFEST_FILE_NAME}",
                dir.display()
            ),
            Self::MissingModEntry { name, entry } => write!(
                f,
                "cannot load mod `{name}`: its entry {} is not a file",
                entry.display()
            ),
            Self::ImageInMinimal(image) => write!(
                f,
                "the project shows an image, `{}`, which cannot be done in minimal mode: run it without `--minimal`",
                image.escape_debug()
            ),
        }
    }
}

impl std::error::Error for RunError {}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::asset::io::memory::{Dir, MemoryAssetReader};
    use std::collections::BTreeSet;
    use std::sync::Mutex;

    fn options() -> RunOptions {
        RunOptions {
            project_dir: "nowhere".into(),
            minimal: true,
            mods: vec![ModSource {
                name: "ui".to_owned(),
                dir: "mods/ui".into(),
                entry: "ui.wasm".into(),
                config: None,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn a_project_that_is_not_there_is_an_error() {
        let result = Rune::new().with_options(options()).app();
        let Err(RunError::NotAProject(dir)) = result else {
            panic!("it should not be found");
        };
        assert!(dir.is_absolute() && dir.ends_with("nowhere"), "{dir:?}");
    }

    #[test]
    fn a_dir_reader_replaces_the_file_system() {
        let dirs = Arc::new(Mutex::new(BTreeSet::new()));
        let asked = Arc::clone(&dirs);
        let rune = Rune::new()
            .with_options(options())
            .with_dir_reader(move |dir| {
                asked.lock().unwrap().insert(dir.to_owned());
                Box::new(MemoryAssetReader {
                    root: Dir::default(),
                })
            });
        assert!(rune.app().is_ok());
        let expected = [PathBuf::from("mods/ui"), PathBuf::from("nowhere/assets")];
        assert_eq!(*dirs.lock().unwrap(), BTreeSet::from(expected));
    }
}
