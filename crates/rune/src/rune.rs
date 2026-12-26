use bevy::app::{App, AppExit};
use bevy_rune::{ModSource, RunePlugin};
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

/// Name of the project manifest inside a project directory.
const MANIFEST_FILE_NAME: &str = "rune.toml";

/// Name of the assets directory inside a project directory.
const ASSETS_DIR: &str = "assets";

#[derive(Default)]
pub struct Rune {
    run_options: RunOptions,
}

impl Rune {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_options(mut self, run_options: RunOptions) -> Self {
        self.run_options = run_options;
        self
    }

    /// Runs the project, with the mods in its options.
    ///
    /// Nothing is resolved here: whoever runs the project, such as the `rune` front through
    /// `rune-rt`, resolves its mods first and passes them in [`RunOptions::mods`]. Fails before
    /// the app starts if the project directory has no `rune.toml`, or if a mod's entry
    /// component is not there: a mod that fails to load once the app runs is only logged,
    /// and minimal mode has no log, so the app would run on without it.
    pub fn run(&self) -> Result<AppExit, RunError> {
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

        let rune_plugin = RunePlugin::builder()
            .minimal(self.run_options.minimal)
            .debug(self.run_options.debug)
            .args(self.run_options.args.clone())
            .asset_dir(project_dir.join(ASSETS_DIR))
            .mods(self.run_options.mods.clone())
            .build();

        Ok(App::new().add_plugins(rune_plugin).run())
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
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            project_dir: PathBuf::from("."),
            minimal: false,
            debug: false,
            args: Vec::new(),
            mods: Vec::new(),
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
        }
    }
}

impl std::error::Error for RunError {}
