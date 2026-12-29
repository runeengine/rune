//! Reads assets from the `File`s the front gives, such as those of its private file system.

use bevy::asset::io::{AssetReader, AssetReaderError, PathStream, Reader, VecReader};
use js_sys::{Array, Uint8Array};
use std::cell::OnceCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::File;

thread_local! {
    /// The files by path. They cannot be in the reader, which has to be `Send`.
    static FILES: OnceCell<HashMap<PathBuf, File>> = const { OnceCell::new() };
}

/// Reads the `File`s in a directory. Nothing is read before it is asked for.
pub struct FilesReader(PathBuf);

impl FilesReader {
    /// A reader of all `files`, of which a page can have only one set.
    pub fn new(files: HashMap<PathBuf, File>) -> Self {
        FILES.with(|all| all.set(files).expect("a page starts one project"));
        Self(PathBuf::new())
    }

    /// The reader of the directory `dir` in this one.
    pub fn of(&self, dir: &Path) -> Self {
        Self(self.0.join(dir))
    }

    async fn bytes(&self, path: &Path) -> Result<Vec<u8>, AssetReaderError> {
        let name = path.display();
        let file = FILES
            .with(|all| all.get()?.get(&self.0.join(path)).cloned())
            .ok_or_else(|| AssetReaderError::NotFound(path.to_owned()))?;
        let buffer = JsFuture::from(file.array_buffer()).await.map_err(|e| {
            AssetReaderError::Io(std::io::Error::other(format!("{name}: {e:?}")).into())
        })?;
        Ok(Uint8Array::new(&buffer).to_vec())
    }
}

impl AssetReader for FilesReader {
    async fn read<'a>(&'a self, path: &'a Path) -> Result<impl Reader + 'a, AssetReaderError> {
        Ok(VecReader::new(self.bytes(path).await?))
    }

    async fn read_meta<'a>(&'a self, path: &'a Path) -> Result<impl Reader + 'a, AssetReaderError> {
        let mut meta = path.as_os_str().to_owned();
        meta.push(".meta");
        Ok(VecReader::new(self.bytes(Path::new(&meta)).await?))
    }

    async fn read_directory<'a>(
        &'a self,
        _path: &'a Path,
    ) -> Result<Box<PathStream>, AssetReaderError> {
        // As Bevy's own reader for the web, which cannot list directories.
        Ok(Box::new(bevy::tasks::futures_lite::stream::empty()))
    }

    async fn is_directory<'a>(&'a self, _path: &'a Path) -> Result<bool, AssetReaderError> {
        Ok(false)
    }
}

/// The `[name, File]` pairs in `pairs`.
pub fn parse(pairs: &Array) -> Result<Vec<(String, File)>, JsError> {
    pairs
        .iter()
        .map(|pair| {
            let pair = Array::from(&pair);
            let name = pair.get(0).as_string();
            let file = pair.get(1).dyn_into::<File>().ok();
            name.zip(file)
                .ok_or_else(|| JsError::new("expected a list of [name, File]"))
        })
        .collect()
}
