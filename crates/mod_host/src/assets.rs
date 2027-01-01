//! The assets that mods load: files of the project, by their path.

use anyhow::{Result, anyhow, bail};
use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, AssetPath, AssetServer, LoadContext, LoadState, UntypedHandle};
use bevy::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// Starts loading the image at a path. Returns `None` if images cannot be shown.
pub type LoadImage =
    Arc<dyn Fn(&AssetServer, AssetPath<'static>) -> Option<UntypedHandle> + Send + Sync>;

/// A file that a mod reads, whatever is in it.
#[derive(Asset, TypePath)]
pub struct File(pub Vec<u8>);

/// Loads any file. It has no extensions, so Bevy only takes it for what is loaded as a [`File`].
#[derive(TypePath)]
struct FileLoader;

impl AssetLoader for FileLoader {
    type Asset = File;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        _load_context: &mut LoadContext<'_>,
    ) -> std::io::Result<File> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        Ok(File(bytes))
    }
}

pub fn plugin(app: &mut App) {
    app.init_asset::<File>().register_asset_loader(FileLoader);
}

/// The `kind` of the interface.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Image,
    File,
}

/// The `state` of the interface.
#[derive(Debug, PartialEq)]
pub enum State {
    Loading,
    Loaded,
    Failed(String),
}

/// What loads assets.
#[derive(Clone)]
pub struct Loader {
    pub server: AssetServer,
    /// `None` if images cannot be shown.
    pub image: Option<LoadImage>,
}

/// The assets that one mod loaded. They stay loaded for as long as this is there.
pub struct Loaded {
    loader: Loader,
    handles: Mutex<HashMap<(Kind, String), UntypedHandle>>,
}

impl Loaded {
    pub fn new(loader: Loader) -> Self {
        Self {
            loader,
            handles: Mutex::default(),
        }
    }

    /// Starts loading it, unless it was before, and says how far it is.
    pub fn load(&self, path: String, kind: Kind) -> State {
        let mut handles = self.handles.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (kind, path);
        if !handles.contains_key(&key) {
            match self.start(&key.1, kind) {
                Ok(handle) => handles.insert(key.clone(), handle),
                Err(error) => return State::Failed(error.to_string()),
            };
        }
        match self.loader.server.load_state(&handles[&key]) {
            LoadState::NotLoaded | LoadState::Loading => State::Loading,
            LoadState::Loaded => State::Loaded,
            LoadState::Failed(error) => State::Failed(error.to_string()),
        }
    }

    fn start(&self, path: &str, kind: Kind) -> Result<UntypedHandle> {
        check_path(path)?;
        let server = &self.loader.server;
        let path = AssetPath::parse(path).into_owned();
        match (kind, &self.loader.image) {
            (Kind::File, _) => Some(server.load::<File>(path).untyped()),
            (Kind::Image, Some(load)) => load(server, path),
            (Kind::Image, None) => None,
        }
        .ok_or_else(|| anyhow!("images cannot be shown here"))
    }

    pub fn unload(&self, path: String, kind: Kind) {
        let mut handles = self.handles.lock().unwrap_or_else(PoisonError::into_inner);
        handles.remove(&(kind, path));
    }

    /// What is in a file, if this mod has loaded it.
    pub fn read(&self, path: String, files: &Assets<File>) -> Option<Vec<u8>> {
        let handles = self.handles.lock().unwrap_or_else(PoisonError::into_inner);
        let handle = handles.get(&(Kind::File, path))?;
        let file = files.get(&handle.clone().typed::<File>())?;
        Some(file.0.clone())
    }
}

/// Only paths in the assets of the project, as configs can have: Bevy takes what is before `://` for where to look,
/// such as the directory of a mod, and what is after `#` for a part of the asset.
fn check_path(path: &str) -> Result<()> {
    if path.contains(['\\', ':', '#']) || path.contains(char::is_control) {
        bail!("the path `{path}` of an asset has characters that it cannot have");
    }
    if path.split('/').any(|part| matches!(part, "" | "." | "..")) {
        bail!("the path `{path}` of an asset must be relative, without `.`, `..` or empty parts");
    }
    Ok(())
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use std::time::Duration;

    /// An app whose assets are the files of this crate.
    fn app() -> (App, Loader) {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin {
                file_path: env!("CARGO_MANIFEST_DIR").to_owned(),
                ..Default::default()
            },
            plugin,
        ));
        app.finish();
        app.cleanup();
        let server = app.world().resource::<AssetServer>().clone();
        (
            app,
            Loader {
                server,
                image: None,
            },
        )
    }

    /// What `load` says once it is done.
    fn wait(app: &mut App, loaded: &Loaded, path: &str) -> State {
        for _ in 0..500 {
            let state = loaded.load(path.to_owned(), Kind::File);
            if state != State::Loading {
                return state;
            }
            app.update();
            std::thread::sleep(Duration::from_millis(10));
        }
        State::Loading
    }

    fn read(app: &App, loaded: &Loaded, path: &str) -> Option<Vec<u8>> {
        loaded.read(path.to_owned(), app.world().resource())
    }

    #[test]
    fn files_are_read_once_they_are_loaded() {
        let (mut app, loader) = app();
        let (one, other) = (Loaded::new(loader.clone()), Loaded::new(loader));
        // One with an ending that Bevy does not know, and one without.
        for path in ["wit/rmod-api.wit", "LICENSE-MIT"] {
            assert_eq!(read(&app, &one, path), None);
            assert_eq!(one.load(path.to_owned(), Kind::File), State::Loading);
            assert_eq!(wait(&mut app, &one, path), State::Loaded);
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            let bytes = std::fs::read(dir.join(path)).unwrap();
            assert_eq!(read(&app, &one, path), Some(bytes));
            // That another mod loaded it is no reason that this one can read it.
            assert_eq!(read(&app, &other, path), None);
            one.unload(path.to_owned(), Kind::File);
            assert_eq!(read(&app, &one, path), None);
        }
    }

    #[test]
    fn what_cannot_be_loaded_says_so() {
        let (mut app, loader) = app();
        let loaded = Loaded::new(loader);
        for path in [
            "../a",
            "/a",
            "",
            "a//b",
            "rmod-ui://a",
            "C:/a",
            "a\\b",
            "a#b",
        ] {
            let state = loaded.load(path.to_owned(), Kind::File);
            assert!(matches!(state, State::Failed(_)), "{path}: {state:?}");
        }
        let missing = wait(&mut app, &loaded, "missing.json");
        assert!(matches!(missing, State::Failed(_)), "{missing:?}");
        let image = loaded.load("a.png".to_owned(), Kind::Image);
        assert!(matches!(image, State::Failed(_)), "{image:?}");
    }
}
