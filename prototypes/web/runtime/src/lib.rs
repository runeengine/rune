//! Runs a prepared Rune project in a browser: what `rune-rt` is natively.
//!
//! Like `rune-rt`, it resolves, downloads and checks nothing: the front (`www/rune-web.js`)
//! gives it the project's files, which it reads as they are needed, and its compiled mods.

mod files;
mod timing;

use files::FilesReader;
use js_sys::Array;
use rune::{ModSource, RunOptions, Rune};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use wasm_bindgen::prelude::*;
use wasvy_web::WebLoaderPlugin;
use web_sys::File;

/// The assets directory, and that of mods, as `FilesReader` knows them.
const ASSETS_DIR: &str = "assets";
const MODS_DIR: &str = "mods";

/// Starts the project in the canvas `canvas` (a CSS selector), and returns while it runs.
///
/// `assets` holds a `[path, File]` for each asset, by its path in the assets directory, and
/// `mods` a `[name, File]` for each mod, in the order they are loaded, compiled by the
/// compiler of this same build: anything else is unsafe to load.
#[wasm_bindgen]
pub fn start(canvas: String, assets: &Array, mods: &Array) -> Result<(), JsError> {
    console_error_panic_hook::set_once();
    let assets = files::parse(assets)?;
    let mods = files::parse(mods)?;
    let sources = mods.iter().map(|(name, _)| mod_source(name)).collect();
    let mods = mods.into_iter().map(|(name, file)| {
        let source = mod_source(&name);
        (source.dir.join(source.entry), file)
    });
    let assets = assets
        .into_iter()
        .map(|(path, file)| (Path::new(ASSETS_DIR).join(path), file));
    let files: HashMap<PathBuf, File> = assets.chain(mods).collect();
    let reader = FilesReader::new(files);

    let options = RunOptions {
        project_dir: PathBuf::new(),
        mods: sources,
        ..Default::default()
    };
    Rune::new()
        .with_options(options)
        .with_dir_reader(move |dir| Box::new(reader.of(dir)))
        .with_canvas(canvas)
        .app()?
        .add_plugins((WebLoaderPlugin, timing::plugin))
        .run();
    Ok(())
}

fn mod_source(name: &str) -> ModSource {
    ModSource {
        name: name.to_owned(),
        dir: Path::new(MODS_DIR).join(name),
        entry: "mod.wasm".into(),
    }
}
