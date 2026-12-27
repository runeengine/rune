//! Persistence of mods: their owners and published versions.

use jiff::Timestamp;
use registry_core::{StoreError, UserId};
use rmod::{Checksum, ContentHash, Manifest};
use semver::Version;
use std::cmp::Ordering;
use std::fmt;
use std::future::Future;
use std::sync::Mutex;

/// A published version of a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRecord {
    /// The version's `rmod.toml`, as published.
    pub manifest_toml: String,
    /// `manifest_toml` parsed; its name and version are the record's.
    pub manifest: Manifest,
    /// Checksum of the archive, under which it is stored.
    pub checksum: Checksum,
    /// Content hash of `rmod.toml` and the entry, which identifies the mod.
    pub content_hash: ContentHash,
    /// Size of the archive, in bytes.
    pub size: u64,
    pub yanked: bool,
    pub published_at: Timestamp,
    pub published_by: UserId,
}

impl VersionRecord {
    pub fn name(&self) -> &str {
        &self.manifest.module.name
    }

    pub fn version(&self) -> &Version {
        &self.manifest.module.version
    }
}

/// Why a version could not be published.
#[derive(Debug)]
pub enum PublishError {
    /// A version with the same precedence (ignoring build metadata) is already published.
    VersionExists,
    /// Another mod has a name that differs only in `-` and `_`.
    NameTaken {
        existing: String,
    },
    Store(StoreError),
}

impl fmt::Display for PublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VersionExists => f.write_str("this version is already published"),
            Self::NameTaken { existing } => {
                write!(f, "the name is too close to the existing mod `{existing}`")
            }
            Self::Store(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for PublishError {}

impl From<StoreError> for PublishError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// One page of the mods found by [`PackageStore::search`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchPage {
    pub names: Vec<String>,
    /// Number of matching mods across all pages.
    pub total: u64,
}

/// Persistence of mods. A mod exists once its first version is published.
pub trait PackageStore: Send + Sync {
    /// Owners of `name`; empty if the mod does not exist.
    fn owners(&self, name: &str) -> impl Future<Output = Result<Vec<UserId>, StoreError>> + Send;

    /// Versions of `name`, oldest first; empty if the mod does not exist.
    fn versions(
        &self,
        name: &str,
    ) -> impl Future<Output = Result<Vec<VersionRecord>, StoreError>> + Send;

    /// Records a new version. If the mod does not exist yet, it is created with the
    /// publisher as its owner.
    fn publish(
        &self,
        record: VersionRecord,
    ) -> impl Future<Output = Result<(), PublishError>> + Send;

    /// Mods whose name contains `query`, reading `-` as `_` in both: the names of `limit`
    /// of them from `offset`, in name order, and how many match in all. An empty query
    /// matches every mod.
    fn search(
        &self,
        query: &str,
        offset: u64,
        limit: u64,
    ) -> impl Future<Output = Result<SearchPage, StoreError>> + Send;

    /// Makes `users` owners of `name`, besides those it has. Returns whether the mod exists.
    fn add_owners(
        &self,
        name: &str,
        users: &[UserId],
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Removes `users` from the owners of `name`, ignoring those that are not. Changes
    /// nothing and returns `false` if no owner would be left, or the mod does not exist: a
    /// mod without owners would be anyone's to take.
    ///
    /// The check and the change are one step, so that owners removing each other at the same
    /// time cannot leave none.
    fn remove_owners(
        &self,
        name: &str,
        users: &[UserId],
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Sets whether `name` at `version` is yanked. Returns whether that version exists.
    fn set_yanked(
        &self,
        name: &str,
        version: &Version,
        yanked: bool,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;
}

/// The name that mod names are compared by when deciding whether one is taken: `-` and `_`
/// are the same, so `my-mod` and `my_mod` cannot both exist.
pub fn canonical_name(name: &str) -> String {
    name.replace('-', "_")
}

/// Whether two versions are the same for publishing: equal ignoring build metadata.
pub fn same_version(a: &Version, b: &Version) -> bool {
    a.cmp_precedence(b) == Ordering::Equal
}

/// [`PackageStore`] in memory, for tests and trying out the registry.
#[derive(Debug, Default)]
pub struct MemoryPackageStore {
    mods: Mutex<Vec<MemoryMod>>,
}

#[derive(Debug)]
struct MemoryMod {
    name: String,
    owners: Vec<UserId>,
    versions: Vec<VersionRecord>,
}

impl MemoryPackageStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn mods(&self) -> std::sync::MutexGuard<'_, Vec<MemoryMod>> {
        self.mods.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl PackageStore for MemoryPackageStore {
    async fn owners(&self, name: &str) -> Result<Vec<UserId>, StoreError> {
        Ok(self
            .mods()
            .iter()
            .find(|m| m.name == name)
            .map(|m| m.owners.clone())
            .unwrap_or_default())
    }

    async fn versions(&self, name: &str) -> Result<Vec<VersionRecord>, StoreError> {
        let mut versions = self
            .mods()
            .iter()
            .find(|m| m.name == name)
            .map(|m| m.versions.clone())
            .unwrap_or_default();
        versions.sort_by(|a, b| a.version().cmp(b.version()));
        Ok(versions)
    }

    async fn publish(&self, record: VersionRecord) -> Result<(), PublishError> {
        let mut mods = self.mods();
        let canonical = canonical_name(record.name());
        match mods
            .iter_mut()
            .find(|m| canonical_name(&m.name) == canonical)
        {
            Some(existing) if existing.name != record.name() => Err(PublishError::NameTaken {
                existing: existing.name.clone(),
            }),
            Some(existing) => {
                if existing
                    .versions
                    .iter()
                    .any(|v| same_version(v.version(), record.version()))
                {
                    return Err(PublishError::VersionExists);
                }
                existing.versions.push(record);
                Ok(())
            }
            None => {
                mods.push(MemoryMod {
                    name: record.name().to_owned(),
                    owners: vec![record.published_by.clone()],
                    versions: vec![record],
                });
                Ok(())
            }
        }
    }

    async fn search(&self, query: &str, offset: u64, limit: u64) -> Result<SearchPage, StoreError> {
        let query = canonical_name(query);
        let mut names: Vec<String> = self
            .mods()
            .iter()
            .filter(|m| canonical_name(&m.name).contains(&query))
            .map(|m| m.name.clone())
            .collect();
        names.sort();
        let total = names.len() as u64;
        let names = names
            .into_iter()
            .skip(usize::try_from(offset).unwrap_or(usize::MAX))
            .take(usize::try_from(limit).unwrap_or(usize::MAX))
            .collect();
        Ok(SearchPage { names, total })
    }

    async fn add_owners(&self, name: &str, users: &[UserId]) -> Result<bool, StoreError> {
        let mut mods = self.mods();
        let Some(existing) = mods.iter_mut().find(|m| m.name == name) else {
            return Ok(false);
        };
        for user in users {
            if !existing.owners.contains(user) {
                existing.owners.push(user.clone());
            }
        }
        Ok(true)
    }

    async fn remove_owners(&self, name: &str, users: &[UserId]) -> Result<bool, StoreError> {
        let mut mods = self.mods();
        let Some(existing) = mods.iter_mut().find(|m| m.name == name) else {
            return Ok(false);
        };
        if existing.owners.iter().all(|owner| users.contains(owner)) {
            return Ok(false);
        }
        existing.owners.retain(|owner| !users.contains(owner));
        Ok(true)
    }

    async fn set_yanked(
        &self,
        name: &str,
        version: &Version,
        yanked: bool,
    ) -> Result<bool, StoreError> {
        let mut mods = self.mods();
        let record = mods
            .iter_mut()
            .filter(|m| m.name == name)
            .flat_map(|m| m.versions.iter_mut())
            .find(|v| v.version() == version);
        Ok(match record {
            Some(record) => {
                record.yanked = yanked;
                true
            }
            None => false,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn record(name: &str, version: &str, publisher: &str) -> VersionRecord {
        let manifest_toml =
            format!("[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"{name}.wasm\"\n");
        VersionRecord {
            manifest: manifest_toml.parse().unwrap(),
            manifest_toml,
            checksum: Checksum::of(version.as_bytes()),
            content_hash: ContentHash::of_files([("rmod.toml", version.as_bytes())]),
            size: 42,
            yanked: false,
            published_at: Timestamp::from_second(1_800_000_000).unwrap(),
            published_by: UserId(publisher.into()),
        }
    }

    /// Checks the behavior every [`PackageStore`] must have.
    pub async fn exercise(store: &impl PackageStore) {
        assert!(store.owners("ui").await.unwrap().is_empty());
        assert!(store.versions("ui").await.unwrap().is_empty());

        store.publish(record("ui", "1.1.0", "alice")).await.unwrap();
        store.publish(record("ui", "1.0.0", "alice")).await.unwrap();
        assert_eq!(store.owners("ui").await.unwrap(), [UserId("alice".into())]);
        let versions: Vec<_> = store
            .versions("ui")
            .await
            .unwrap()
            .into_iter()
            .map(|v| v.version().to_string())
            .collect();
        assert_eq!(versions, ["1.0.0", "1.1.0"]);
        assert_eq!(
            store.versions("ui").await.unwrap()[0],
            record("ui", "1.0.0", "alice")
        );

        let err = store
            .publish(record("ui", "1.0.0", "alice"))
            .await
            .unwrap_err();
        assert!(matches!(err, PublishError::VersionExists), "{err}");
        let err = store
            .publish(record("ui", "1.0.0+build", "alice"))
            .await
            .unwrap_err();
        assert!(matches!(err, PublishError::VersionExists), "{err}");
        store
            .publish(record("my_ui", "1.0.0", "alice"))
            .await
            .unwrap();
        let err = store
            .publish(record("my-ui", "2.0.0", "bob"))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, PublishError::NameTaken { existing } if existing == "my_ui"),
            "{err}"
        );
        assert!(store.versions("my-ui").await.unwrap().is_empty());

        // Mods now: `my_ui`, `ui`.
        let page = |names: &[&str], total| SearchPage {
            names: names.iter().map(|n| n.to_string()).collect(),
            total,
        };
        assert_eq!(
            store.search("", 0, 10).await.unwrap(),
            page(&["my_ui", "ui"], 2)
        );
        assert_eq!(
            store.search("my-u", 0, 10).await.unwrap(),
            page(&["my_ui"], 1)
        );
        assert_eq!(store.search("ui", 1, 10).await.unwrap(), page(&["ui"], 2));
        assert_eq!(store.search("ui", 0, 1).await.unwrap(), page(&["my_ui"], 2));
        assert_eq!(store.search("nothing", 0, 10).await.unwrap(), page(&[], 0));

        let [alice, bob, carol] = ["alice", "bob", "carol"].map(|id| UserId(id.into()));
        // Those who already are owners stay so once.
        let added = [alice.clone(), bob.clone(), bob.clone()];
        assert!(store.add_owners("ui", &added).await.unwrap());
        assert_eq!(
            store.owners("ui").await.unwrap(),
            [alice.clone(), bob.clone()]
        );
        assert_eq!(
            store.owners("my_ui").await.unwrap(),
            std::slice::from_ref(&alice)
        );
        // The last owners cannot be removed, together or alone.
        let all = [alice.clone(), bob.clone()];
        assert!(!store.remove_owners("ui", &all).await.unwrap());
        assert_eq!(store.owners("ui").await.unwrap(), all);
        let removed = [alice, carol];
        assert!(store.remove_owners("ui", &removed).await.unwrap());
        let bob = [bob];
        assert_eq!(store.owners("ui").await.unwrap(), bob);
        assert!(!store.remove_owners("ui", &bob).await.unwrap());
        assert_eq!(store.owners("ui").await.unwrap(), bob);
        assert!(!store.add_owners("other", &bob).await.unwrap());
        assert!(!store.remove_owners("other", &bob).await.unwrap());
        assert!(store.owners("other").await.unwrap().is_empty());

        let v1 = Version::new(1, 0, 0);
        assert!(store.set_yanked("ui", &v1, true).await.unwrap());
        assert!(store.versions("ui").await.unwrap()[0].yanked);
        assert!(store.set_yanked("ui", &v1, false).await.unwrap());
        assert!(!store.versions("ui").await.unwrap()[0].yanked);
        assert!(
            !store
                .set_yanked("ui", &Version::new(9, 0, 0), true)
                .await
                .unwrap()
        );
        assert!(!store.set_yanked("other", &v1, true).await.unwrap());
    }

    #[tokio::test]
    async fn memory_store() {
        exercise(&MemoryPackageStore::new()).await;
    }
}
