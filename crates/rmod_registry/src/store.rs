//! Persistence of mods: their published versions. Who may publish them is up to their scope,
//! which [`AccountStore`](registry_core::AccountStore) keeps.

use jiff::Timestamp;
use registry_core::{ScopeId, StoreError, UserId};
use rmod::{Checksum, ContentHash, Manifest, Package};
use semver::Version;
use std::cmp::Ordering;
use std::collections::BTreeMap;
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
    /// Content hash of `rmod.toml` and the files it names, which identifies the mod.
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

/// The JSON Schemas of a version, as its author wrote them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Schemas {
    /// That of its config, if it takes one.
    pub config: Option<String>,
    /// Those of its components, by their names.
    pub components: BTreeMap<String, String>,
}

impl Schemas {
    pub fn of(package: &Package) -> Self {
        let components = package.component_schemas().into_iter();
        Self {
            config: package.config_schema().map(str::to_owned),
            components: components
                .map(|(name, schema)| (name.to_owned(), schema.to_owned()))
                .collect(),
        }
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
    /// The mod is of an earlier scope with the same name.
    OtherScope,
    Store(StoreError),
}

impl fmt::Display for PublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::VersionExists => f.write_str("this version is already published"),
            Self::NameTaken { existing } => {
                write!(f, "the name is too close to the existing mod `{existing}`")
            }
            Self::OtherScope => f.write_str(OTHER_SCOPE),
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

/// Why a version could not be yanked or unyanked.
#[derive(Debug)]
pub enum YankError {
    /// The mod or the version does not exist.
    NoVersion,
    /// The mod is of an earlier scope with the same name.
    OtherScope,
    Store(StoreError),
}

impl fmt::Display for YankError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoVersion => f.write_str("there is no such version"),
            Self::OtherScope => f.write_str(OTHER_SCOPE),
            Self::Store(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for YankError {}

impl From<StoreError> for YankError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

const OTHER_SCOPE: &str = "the mod is of an earlier scope with the same name";

/// One page of the mods found by [`PackageStore::search`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchPage {
    pub names: Vec<String>,
    /// Number of matching mods across all pages.
    pub total: u64,
}

/// Persistence of mods. A mod exists once its first version is published.
pub trait PackageStore: Send + Sync {
    /// Versions of each of `names`, which are all different, in their order, each oldest first;
    /// empty for mods that do not exist.
    fn versions_of(
        &self,
        names: &[String],
    ) -> impl Future<Output = Result<Vec<Vec<VersionRecord>>, StoreError>> + Send;

    /// Versions of `name`, oldest first; empty if the mod does not exist.
    fn versions(
        &self,
        name: &str,
    ) -> impl Future<Output = Result<Vec<VersionRecord>, StoreError>> + Send {
        async move {
            let mut versions = self.versions_of(&[name.to_owned()]).await?;
            Ok(versions.pop().unwrap_or_default())
        }
    }

    /// Records a new version published in `scope`, creating the mod if it does not exist yet.
    /// `schemas` are those of its archive.
    ///
    /// The mod stays with the scope of its first version. Its name alone does not tell: whoever
    /// keeps the scopes may have lost one, and someone else have made it again.
    fn publish(
        &self,
        record: VersionRecord,
        schemas: Schemas,
        scope: &ScopeId,
    ) -> impl Future<Output = Result<(), PublishError>> + Send;

    /// The schemas of `name` at `version`, none if there is no such version. Apart from the record, as they can be
    /// large and few need them.
    fn schemas(
        &self,
        name: &str,
        version: &Version,
    ) -> impl Future<Output = Result<Schemas, StoreError>> + Send;

    /// Mods whose name contains `query`, reading `-` as `_` in both: the names of `limit`
    /// of them from `offset`, in name order, and how many match in all. An empty query
    /// matches every mod.
    fn search(
        &self,
        query: &str,
        offset: u64,
        limit: u64,
    ) -> impl Future<Output = Result<SearchPage, StoreError>> + Send;

    /// Sets whether `name` at `version` is yanked, for the members of `scope`.
    fn set_yanked(
        &self,
        name: &str,
        version: &Version,
        yanked: bool,
        scope: &ScopeId,
    ) -> impl Future<Output = Result<(), YankError>> + Send;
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
    scope: ScopeId,
    versions: Vec<VersionRecord>,
    schemas: Vec<(Version, Schemas)>,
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
    async fn versions_of(&self, names: &[String]) -> Result<Vec<Vec<VersionRecord>>, StoreError> {
        let mods = self.mods();
        let versions = names.iter().map(|name| {
            let found = mods.iter().find(|m| m.name == *name);
            let mut versions = found.map(|m| m.versions.clone()).unwrap_or_default();
            versions.sort_by(|a, b| a.version().cmp(b.version()));
            versions
        });
        Ok(versions.collect())
    }

    async fn publish(
        &self,
        record: VersionRecord,
        schemas: Schemas,
        scope: &ScopeId,
    ) -> Result<(), PublishError> {
        let schemas = (record.version().clone(), schemas);
        let mut mods = self.mods();
        let canonical = canonical_name(record.name());
        match mods
            .iter_mut()
            .find(|m| canonical_name(&m.name) == canonical)
        {
            Some(existing) if existing.name != record.name() => Err(PublishError::NameTaken {
                existing: existing.name.clone(),
            }),
            Some(existing) if existing.scope != *scope => Err(PublishError::OtherScope),
            Some(existing) => {
                if existing
                    .versions
                    .iter()
                    .any(|v| same_version(v.version(), record.version()))
                {
                    return Err(PublishError::VersionExists);
                }
                existing.versions.push(record);
                existing.schemas.push(schemas);
                Ok(())
            }
            None => {
                mods.push(MemoryMod {
                    name: record.name().to_owned(),
                    scope: scope.clone(),
                    versions: vec![record],
                    schemas: vec![schemas],
                });
                Ok(())
            }
        }
    }

    async fn schemas(&self, name: &str, version: &Version) -> Result<Schemas, StoreError> {
        let mods = self.mods();
        let found = mods.iter().find(|m| m.name == name);
        let mut schemas = found.into_iter().flat_map(|m| &m.schemas);
        let schemas = schemas.find(|(of, _)| of == version);
        Ok(schemas
            .map(|(_, schemas)| schemas.clone())
            .unwrap_or_default())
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

    async fn set_yanked(
        &self,
        name: &str,
        version: &Version,
        yanked: bool,
        scope: &ScopeId,
    ) -> Result<(), YankError> {
        let mut mods = self.mods();
        let found = mods.iter_mut().find(|m| m.name == name);
        let found = found.ok_or(YankError::NoVersion)?;
        if found.scope != *scope {
            return Err(YankError::OtherScope);
        }
        let record = found.versions.iter_mut().find(|v| v.version() == version);
        record.ok_or(YankError::NoVersion)?.yanked = yanked;
        Ok(())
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
        let scope = ScopeId("alice's scope".into());
        assert!(store.versions("ui").await.unwrap().is_empty());

        let schemas = Schemas {
            config: Some("{}".to_owned()),
            components: [("a-b".to_owned(), r#"{ "type": "object" }"#.to_owned())].into(),
        };
        store
            .publish(record("ui", "1.1.0", "alice"), schemas.clone(), &scope)
            .await
            .unwrap();
        store
            .publish(record("ui", "1.0.0", "alice"), Schemas::default(), &scope)
            .await
            .unwrap();
        for (version, expected) in [
            ("1.1.0", schemas),
            ("1.0.0", Schemas::default()),
            ("3.0.0", Schemas::default()),
        ] {
            let found = store.schemas("ui", &version.parse().unwrap()).await;
            assert_eq!(found.unwrap(), expected, "{version}");
        }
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
            .publish(record("ui", "1.0.0", "alice"), Schemas::default(), &scope)
            .await
            .unwrap_err();
        assert!(matches!(err, PublishError::VersionExists), "{err}");
        let err = store
            .publish(
                record("ui", "1.0.0+build", "alice"),
                Schemas::default(),
                &scope,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, PublishError::VersionExists), "{err}");
        store
            .publish(
                record("my_ui", "1.0.0", "alice"),
                Schemas::default(),
                &scope,
            )
            .await
            .unwrap();
        let err = store
            .publish(record("my-ui", "2.0.0", "bob"), Schemas::default(), &scope)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, PublishError::NameTaken { existing } if existing == "my_ui"),
            "{err}"
        );
        assert!(store.versions("my-ui").await.unwrap().is_empty());

        let names = ["ui", "nothing", "my_ui"].map(str::to_owned);
        let versions = store.versions_of(&names).await.unwrap();
        let found: Vec<Vec<_>> = versions
            .iter()
            .map(|of| of.iter().map(|v| (v.name(), v.version().minor)).collect())
            .collect();
        assert_eq!(
            found,
            [vec![("ui", 0), ("ui", 1)], vec![], vec![("my_ui", 0)]]
        );
        assert!(store.versions_of(&[]).await.unwrap().is_empty());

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

        let v1 = Version::new(1, 0, 0);
        let v9 = Version::new(9, 0, 0);
        store.set_yanked("ui", &v1, true, &scope).await.unwrap();
        assert!(store.versions("ui").await.unwrap()[0].yanked);
        store.set_yanked("ui", &v1, false, &scope).await.unwrap();
        assert!(!store.versions("ui").await.unwrap()[0].yanked);
        for (name, version) in [("ui", &v9), ("other", &v1)] {
            let yanked = store.set_yanked(name, version, true, &scope).await;
            assert!(matches!(yanked, Err(YankError::NoVersion)), "{yanked:?}");
        }

        // A mod stays with the scope that published it first.
        let other = ScopeId("another of the same name".into());
        let published = store
            .publish(record("ui", "2.0.0", "bob"), Schemas::default(), &other)
            .await;
        assert!(
            matches!(published, Err(PublishError::OtherScope)),
            "{published:?}"
        );
        let yanked = store.set_yanked("ui", &v1, true, &other).await;
        assert!(matches!(yanked, Err(YankError::OtherScope)), "{yanked:?}");
        let versions = store.versions("ui").await.unwrap();
        assert_eq!(versions.len(), 2);
        assert!(!versions[0].yanked);
    }

    #[tokio::test]
    async fn memory_store() {
        exercise(&MemoryPackageStore::new()).await;
    }
}
