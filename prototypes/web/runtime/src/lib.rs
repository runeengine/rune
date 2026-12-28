//! Runs a prepared Rune project in a browser: what `rune-rt` is natively.
//!
//! Like `rune-rt`, it resolves, downloads and checks nothing: the front (`www/rune-web.js`)
//! gives it the project's files, which it reads as they are needed, and its compiled mods.

mod files;
mod timing;

use bevy::asset::io::{AssetSourceBuilder, AssetSourceId};
use bevy::asset::{AssetMetaCheck, AssetPlugin};
use bevy::prelude::*;
use files::FilesReader;
use js_sys::Array;
use wasm_bindgen::prelude::*;
use wasvy_runtime::plugin::ModRuntimePlugin;
use wasvy_runtime::prelude::Mods;

/// Asset source the mods are loaded from.
const MODS_SOURCE: &str = "mods";

#[derive(Resource)]
struct ModNames(Vec<String>);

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
    let names = mods.iter().map(|(name, _)| name.clone()).collect();
    let mods = mods
        .into_iter()
        .map(|(name, file)| (mod_file(&name), file))
        .collect();
    let assets = FilesReader::new(assets);
    let mods = FilesReader::new(mods);
    let loader = loader()?;

    App::new()
        // Before `AssetPlugin`, which builds the sources.
        .register_asset_source(
            AssetSourceId::Default,
            AssetSourceBuilder::new(move || Box::new(assets)),
        )
        .register_asset_source(
            AssetSourceId::from(MODS_SOURCE),
            AssetSourceBuilder::new(move || Box::new(mods)),
        )
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    meta_check: AssetMetaCheck::Never,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        canvas: Some(canvas),
                        fit_canvas_to_parent: true,
                        ..default()
                    }),
                    ..default()
                }),
        )
        .add_plugins((ModRuntimePlugin::default(), loader, timing::plugin))
        .insert_resource(ModNames(names))
        .add_systems(Startup, load_mods)
        .run();
    Ok(())
}

/// Runs mods as bytecode, with an interpreter that is part of the runtime.
#[cfg(feature = "pulley")]
fn loader() -> Result<impl Plugin, JsError> {
    wasvy_wasm::WasmLoaderPlugin::with_config(&engine::config())
        .map_err(|e| JsError::new(&format!("{e:#}")))
}

/// Runs mods with the browser's own wasm engine.
#[cfg(feature = "jco")]
fn loader() -> Result<impl Plugin, JsError> {
    Ok(jco::JcoLoaderPlugin)
}

fn mod_file(name: &str) -> String {
    format!("{name}.wasm")
}

fn load_mods(names: Res<ModNames>, mut mods: Mods) {
    for name in &names.0 {
        mods.load(format!("{MODS_SOURCE}://{}", mod_file(name)));
    }
}
