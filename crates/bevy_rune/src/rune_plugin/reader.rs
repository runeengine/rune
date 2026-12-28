//! Reading the project's directories from elsewhere than the file system, as in a browser.

use bevy::asset::io::{AssetSourceBuilder, ErasedAssetReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Makes the reader of a directory: that of the assets, or of a mod.
pub type DirReader = dyn Fn(&Path) -> Box<dyn ErasedAssetReader> + Send + Sync;

/// The asset source of the files in `dir`, which are not watched.
pub(crate) fn source(reader: &Arc<DirReader>, dir: PathBuf) -> AssetSourceBuilder {
    let reader = Arc::clone(reader);
    AssetSourceBuilder::new(move || reader(&dir))
}
