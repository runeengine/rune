//! Storage of package archives ("blobs"), apart from the database.
//!
//! Registries store each archive once under a [`BlobKey`] (typically derived from its
//! checksum) and keep only the key in the database. [`FsBlobStore`] keeps them in a directory,
//! which is all a small self-hosted registry needs; object storage such as S3 can be added
//! behind the same trait.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::io;
#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};
use std::sync::Mutex;
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::{AtomicU64, Ordering};

/// Where a blob is stored: `/`-separated segments of `[a-z0-9._-]`, such as
/// `rmod/ab/cd/abcd….rmod`. Safe to use as a relative file path or an object key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlobKey(String);

impl BlobKey {
    pub fn new(key: impl Into<String>) -> Result<Self, InvalidBlobKey> {
        let key = key.into();
        let valid_segment = |segment: &str| {
            !segment.is_empty()
                && !segment.starts_with('.')
                && segment.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')
                })
        };
        if key.split('/').all(valid_segment) {
            Ok(Self(key))
        } else {
            Err(InvalidBlobKey(key))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BlobKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Error returned for a string that cannot be a [`BlobKey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidBlobKey(pub String);

impl fmt::Display for InvalidBlobKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid blob key `{}`: segments must be non-empty, not start with `.` and only \
             contain `a-z`, `0-9`, `.`, `_` and `-`",
            self.0
        )
    }
}

impl std::error::Error for InvalidBlobKey {}

/// Storage of blobs by key.
pub trait BlobStore: Send + Sync {
    /// Stores `data` under `key`, replacing what was there. Readers see either the old or
    /// the new blob, never a partial one.
    fn put(&self, key: &BlobKey, data: Vec<u8>) -> impl Future<Output = io::Result<()>> + Send;

    /// The blob under `key`, if any.
    fn get(&self, key: &BlobKey) -> impl Future<Output = io::Result<Option<Vec<u8>>>> + Send;

    /// Removes the blob under `key`. Removing a missing blob is not an error.
    fn delete(&self, key: &BlobKey) -> impl Future<Output = io::Result<()>> + Send;
}

/// [`BlobStore`] in a directory: the blob `a/b.rmod` is the file `<root>/a/b.rmod`.
#[cfg(not(target_family = "wasm"))]
#[derive(Debug)]
pub struct FsBlobStore {
    root: PathBuf,
    /// Makes temporary file names unique within this process.
    next_temp: AtomicU64,
}

#[cfg(not(target_family = "wasm"))]
impl FsBlobStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            next_temp: AtomicU64::new(0),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn path(&self, key: &BlobKey) -> PathBuf {
        key.as_str()
            .split('/')
            .fold(self.root.clone(), |path, segment| path.join(segment))
    }
}

#[cfg(not(target_family = "wasm"))]
impl BlobStore for FsBlobStore {
    async fn put(&self, key: &BlobKey, data: Vec<u8>) -> io::Result<()> {
        let path = self.path(key);
        let dir = path.parent().expect("blob paths are inside the root");
        tokio::fs::create_dir_all(dir).await?;
        // Write next to the destination, then rename over it, so that the blob appears
        // whole. Keys never start with `.`, so temporary files cannot collide with blobs.
        let temp = dir.join(format!(
            ".tmp-{}-{}",
            std::process::id(),
            self.next_temp.fetch_add(1, Ordering::Relaxed)
        ));
        let result = async {
            tokio::fs::write(&temp, data).await?;
            tokio::fs::rename(&temp, &path).await
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&temp).await;
        }
        result
    }

    async fn get(&self, key: &BlobKey) -> io::Result<Option<Vec<u8>>> {
        match tokio::fs::read(self.path(key)).await {
            Ok(data) => Ok(Some(data)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn delete(&self, key: &BlobKey) -> io::Result<()> {
        match tokio::fs::remove_file(self.path(key)).await {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// [`BlobStore`] in memory, for tests and trying out a registry.
#[derive(Debug, Default)]
pub struct MemoryBlobStore {
    blobs: Mutex<HashMap<BlobKey, Vec<u8>>>,
}

impl MemoryBlobStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn blobs(&self) -> std::sync::MutexGuard<'_, HashMap<BlobKey, Vec<u8>>> {
        self.blobs.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl BlobStore for MemoryBlobStore {
    async fn put(&self, key: &BlobKey, data: Vec<u8>) -> io::Result<()> {
        self.blobs().insert(key.clone(), data);
        Ok(())
    }

    async fn get(&self, key: &BlobKey) -> io::Result<Option<Vec<u8>>> {
        Ok(self.blobs().get(key).cloned())
    }

    async fn delete(&self, key: &BlobKey) -> io::Result<()> {
        self.blobs().remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_keys() {
        for key in ["a", "rmod/ab/cd/abcd.rmod", "x_y-z.0"] {
            assert!(BlobKey::new(key).is_ok(), "{key}");
        }
        for key in [
            "", "/a", "a/", "a//b", "../a", "a/../b", ".tmp", "A", "a b", "a\\b",
        ] {
            assert!(BlobKey::new(key).is_err(), "{key}");
        }
    }

    async fn exercise(store: &impl BlobStore) {
        let key = BlobKey::new("rmod/ab/abc.rmod").unwrap();
        assert_eq!(store.get(&key).await.unwrap(), None);
        store.put(&key, b"one".to_vec()).await.unwrap();
        assert_eq!(store.get(&key).await.unwrap().as_deref(), Some(&b"one"[..]));
        store.put(&key, b"two".to_vec()).await.unwrap();
        assert_eq!(store.get(&key).await.unwrap().as_deref(), Some(&b"two"[..]));
        store.delete(&key).await.unwrap();
        assert_eq!(store.get(&key).await.unwrap(), None);
        store.delete(&key).await.unwrap();
    }

    #[tokio::test]
    async fn memory_store() {
        exercise(&MemoryBlobStore::new()).await;
    }

    #[tokio::test]
    async fn fs_store() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsBlobStore::new(tmp.path());
        exercise(&store).await;

        let key = BlobKey::new("a/b").unwrap();
        store.put(&key, b"data".to_vec()).await.unwrap();
        assert_eq!(
            std::fs::read(tmp.path().join("a").join("b")).unwrap(),
            b"data"
        );
        // No temporary files are left behind.
        let names: Vec<_> = std::fs::read_dir(tmp.path().join("a"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["b"]);
    }
}
