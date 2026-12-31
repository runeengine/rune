//! Runs a prepared Rune project in a browser: what `rune-rt` is natively.
//!
//! Like `rune-rt`, it resolves, downloads and checks nothing: the front (`rune-web.js`)
//! gives it the project's files, which it reads as they are needed, and its compiled mods.

#![cfg(target_family = "wasm")]

mod files;
mod timing;

use files::FilesReader;
use js_sys::Array;
use rune::{ModConfig, ModSource, RunOptions, Rune, Scenes};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use wasm_bindgen::prelude::*;
use wasvy_jco::JcoLoaderPlugin;
use web_sys::File;

/// The assets directory, and that of mods, as `FilesReader` knows them.
const ASSETS_DIR: &str = "assets";
const MODS_DIR: &str = "mods";

/// Starts the project in the canvas `canvas` (a CSS selector), and returns while it runs.
///
/// `assets` holds a `[path, File]` for each asset, by its path in the assets directory, and
/// `mods` a `[name, File]` for each mod, in the order they are loaded, compiled by the
/// compiler of this same build: anything else is unsafe to load. `configs` holds a
/// `[name, the mod's own name, JSON]` for each mod that takes a config, and `scenes` the scenes in JSON, if the
/// project has any.
#[wasm_bindgen]
pub fn start(
    canvas: String,
    assets: &Array,
    mods: &Array,
    configs: &Array,
    scenes: Option<String>,
) -> Result<(), JsError> {
    let assets = files::parse(assets)?;
    let mods = files::parse(mods)?;
    let mut configs = parse_configs(configs)?;
    let scenes = scenes.map(|json| Scenes::from_json(&json).map_err(|e| JsError::new(&e)));
    let scenes = scenes.transpose()?.unwrap_or_default();
    let sources = mods
        .iter()
        .map(|(name, _)| ModSource {
            config: configs.remove(name),
            ..mod_source(name)
        })
        .collect();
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
        scenes,
        ..Default::default()
    };
    Rune::new()
        .with_options(options)
        .with_dir_reader(move |dir| Box::new(reader.of(dir)))
        .with_canvas(canvas)
        .app()?
        .add_plugins((JcoLoaderPlugin, timing::plugin))
        .run();
    Ok(())
}

fn mod_source(name: &str) -> ModSource {
    ModSource {
        name: name.to_owned(),
        dir: Path::new(MODS_DIR).join(name),
        entry: "mod.wasm".into(),
        config: None,
    }
}

/// The configs, by what the project calls the mods.
fn parse_configs(configs: &Array) -> Result<HashMap<String, ModConfig>, JsError> {
    let parse = |entry: JsValue| {
        let entry: Array = entry.dyn_into().ok()?;
        let text = |i| entry.get(i).as_string();
        let (name, json) = (text(1)?, text(2)?);
        Some((text(0)?, ModConfig { name, json }))
    };
    let parsed: Option<_> = configs.iter().map(parse).collect();
    parsed.ok_or_else(|| JsError::new("a config is not `[name, the mod's own name, JSON]`"))
}
