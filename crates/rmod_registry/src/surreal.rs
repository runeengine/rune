//! [`PackageStore`] in SurrealDB, and the registry's schema migrations.

use crate::api::blob_key;
use crate::store::{PackageStore, PublishError, SearchPage, VersionRecord, canonical_name};
use registry_core::BlobStore;
use registry_core::surreal::Migration;
use registry_core::surreal::surrealdb::Surreal;
use registry_core::surreal::surrealdb::engine::any::Any;
use registry_core::surreal::surrealdb::types::{Datetime, SurrealValue};
use registry_core::surreal::{backend, from_datetime, to_datetime, write_error};
use registry_core::{StoreError, UserId};
use semver::{BuildMetadata, Version};

/// Component name under which [`MIGRATIONS`] are recorded.
pub const COMPONENT: &str = "rmod_registry";

/// Migrations of the tables of mods and their versions.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "mods and versions",
        sql: include_str!("surreal/0001_mods.surql"),
    },
    Migration {
        version: 2,
        name: "content hashes",
        sql: include_str!("surreal/0002_content_hash.surql"),
    },
];

/// Applies `registry_core`'s migrations, then this registry's.
pub async fn migrate(db: &Surreal<Any>) -> Result<(), StoreError> {
    registry_core::surreal::migrate(
        db,
        registry_core::surreal::COMPONENT,
        registry_core::surreal::MIGRATIONS,
    )
    .await?;
    registry_core::surreal::migrate(db, COMPONENT, MIGRATIONS).await
}

/// [`PackageStore`] in SurrealDB. Run [`migrate`] first.
#[derive(Debug, Clone)]
pub struct SurrealPackageStore {
    db: Surreal<Any>,
}

impl SurrealPackageStore {
    pub fn new(db: Surreal<Any>) -> Self {
        Self { db }
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct ModRow {
    name: String,
    canonical: String,
    owners: Vec<String>,
    created_at: Datetime,
}

const VERSION_FIELDS: &str = "name, version, version_key, manifest, checksum, content_hash, size, yanked, published_at, \
     published_by";

#[derive(Debug, Clone, SurrealValue)]
struct VersionRow {
    name: String,
    version: String,
    version_key: String,
    manifest: String,
    checksum: String,
    /// Missing only for versions published before content hashes, until
    /// [`backfill_content_hashes`] fills them in.
    content_hash: Option<String>,
    size: i64,
    yanked: bool,
    published_at: Datetime,
    published_by: String,
}

impl From<&VersionRecord> for VersionRow {
    fn from(record: &VersionRecord) -> Self {
        let version = record.version();
        VersionRow {
            name: record.name().to_owned(),
            version: version.to_string(),
            version_key: version_key(version),
            manifest: record.manifest_toml.clone(),
            checksum: record.checksum.to_string(),
            content_hash: Some(record.content_hash.to_string()),
            size: i64::try_from(record.size).expect("archives are smaller than 2^63 bytes"),
            yanked: record.yanked,
            published_at: to_datetime(record.published_at),
            published_by: record.published_by.0.clone(),
        }
    }
}

impl TryFrom<VersionRow> for VersionRecord {
    type Error = StoreError;

    fn try_from(row: VersionRow) -> Result<Self, StoreError> {
        let corrupt = |what: String| {
            StoreError::Backend(format!("version {} of `{}`: {what}", row.version, row.name).into())
        };
        let manifest = row.manifest.parse().map_err(|e| corrupt(format!("{e}")))?;
        let checksum = row.checksum.parse().map_err(|e| corrupt(format!("{e}")))?;
        let content_hash = row
            .content_hash
            .as_deref()
            .ok_or_else(|| {
                corrupt("no content hash; it is filled in when the registry starts".into())
            })?
            .parse()
            .map_err(|e| corrupt(format!("content hash: {e}")))?;
        Ok(VersionRecord {
            manifest,
            manifest_toml: row.manifest,
            checksum,
            content_hash,
            size: u64::try_from(row.size).map_err(|e| corrupt(format!("size: {e}")))?,
            yanked: row.yanked,
            published_at: from_datetime(&row.published_at),
            published_by: UserId(row.published_by),
        })
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct NameRow {
    name: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct UnhashedRow {
    name: String,
    version: String,
    checksum: String,
}

/// Computes the content hash of every version published before content hashes, from its
/// stored archive. Returns how many were filled in. Run it after [`migrate`].
pub async fn backfill_content_hashes(
    db: &Surreal<Any>,
    blobs: &impl BlobStore,
) -> Result<usize, StoreError> {
    let rows: Vec<UnhashedRow> = db
        .query("SELECT name, version, checksum FROM rmod_version WHERE content_hash = NONE")
        .await
        .and_then(|r| r.check())
        .map_err(backend)?
        .take(0)
        .map_err(backend)?;
    for row in &rows {
        let failed = |what: String| {
            StoreError::Backend(format!("version {} of `{}`: {what}", row.version, row.name).into())
        };
        let checksum: rmod::Checksum = row
            .checksum
            .parse()
            .map_err(|e| failed(format!("checksum: {e}")))?;
        let archive = blobs
            .get(&blob_key(&checksum))
            .await
            .map_err(|e| failed(format!("reading the archive: {e}")))?
            .ok_or_else(|| failed("the archive is missing".into()))?;
        // The archive was accepted when published, under limits that may have been raised
        // since: read it without them.
        let limits = rmod::Limits {
            max_unpacked_size: u64::MAX,
        };
        let package = rmod::Package::from_archive(&archive, limits)
            .map_err(|e| failed(format!("reading the archive: {e}")))?;
        db.query(
            "UPDATE rmod_version SET content_hash = $hash
             WHERE name = $name AND version = $version RETURN NONE",
        )
        .bind(("hash", package.content_hash().to_string()))
        .bind(("name", row.name.clone()))
        .bind(("version", row.version.clone()))
        .await
        .and_then(|r| r.check())
        .map_err(backend)?;
    }
    Ok(rows.len())
}

/// `version` without build metadata, which publishing ignores.
fn version_key(version: &Version) -> String {
    Version {
        build: BuildMetadata::EMPTY,
        ..version.clone()
    }
    .to_string()
}

impl SurrealPackageStore {
    /// Runs `query`, which changes the mod `$name` by `$users` and returns the names of the
    /// mods it changed. Returns whether there was one.
    async fn change_owners(
        &self,
        query: &str,
        name: &str,
        users: &[UserId],
    ) -> Result<bool, StoreError> {
        let users: Vec<String> = users.iter().map(|user| user.0.clone()).collect();
        let changed: Vec<String> = self
            .db
            .query(query)
            .bind(("name", name.to_owned()))
            .bind(("users", users))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(!changed.is_empty())
    }
}

impl PackageStore for SurrealPackageStore {
    async fn owners(&self, name: &str) -> Result<Vec<UserId>, StoreError> {
        let owners: Vec<Vec<String>> = self
            .db
            .query("SELECT VALUE owners FROM rmod WHERE name = $name")
            .bind(("name", name.to_owned()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(owners
            .into_iter()
            .next()
            .unwrap_or_default()
            .into_iter()
            .map(UserId)
            .collect())
    }

    async fn versions(&self, name: &str) -> Result<Vec<VersionRecord>, StoreError> {
        let rows: Vec<VersionRow> = self
            .db
            .query(format!(
                "SELECT {VERSION_FIELDS} FROM rmod_version WHERE name = $name"
            ))
            .bind(("name", name.to_owned()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        let mut versions = rows
            .into_iter()
            .map(VersionRecord::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        versions.sort_by(|a, b| a.version().cmp(b.version()));
        Ok(versions)
    }

    async fn publish(&self, record: VersionRecord) -> Result<(), PublishError> {
        let name = record.name().to_owned();
        let canonical = canonical_name(&name);
        let existing: Option<String> = self
            .db
            .query("SELECT VALUE name FROM rmod WHERE canonical = $canonical")
            .bind(("canonical", canonical.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        let row = VersionRow::from(&record);
        match existing {
            Some(existing) if existing != name => Err(PublishError::NameTaken { existing }),
            Some(_) => {
                let result = self
                    .db
                    .query("CREATE rmod_version CONTENT $row RETURN NONE")
                    .bind(("row", row))
                    .await
                    .and_then(|r| r.check());
                match result {
                    Err(e) if e.is_already_exists() => Err(PublishError::VersionExists),
                    Err(e) => Err(backend(e).into()),
                    Ok(_) => Ok(()),
                }
            }
            None => {
                let new_mod = ModRow {
                    name,
                    canonical,
                    owners: vec![record.published_by.0.clone()],
                    created_at: to_datetime(record.published_at),
                };
                // A concurrent publish of the same new mod fails on the unique indexes and
                // reports a conflict.
                self.db
                    .query(
                        "BEGIN TRANSACTION;
                         CREATE rmod CONTENT $mod RETURN NONE;
                         CREATE rmod_version CONTENT $row RETURN NONE;
                         COMMIT TRANSACTION;",
                    )
                    .bind(("mod", new_mod))
                    .bind(("row", row))
                    .await
                    .and_then(|r| r.check())
                    .map_err(write_error)?;
                Ok(())
            }
        }
    }

    async fn search(&self, query: &str, offset: u64, limit: u64) -> Result<SearchPage, StoreError> {
        let mut response = self
            .db
            .query(
                "SELECT name FROM rmod WHERE string::contains(canonical, $query)
                 ORDER BY name LIMIT $limit START $offset;
                 RETURN count(SELECT name FROM rmod WHERE string::contains(canonical, $query));",
            )
            .bind(("query", canonical_name(query)))
            .bind(("limit", i64::try_from(limit).unwrap_or(i64::MAX)))
            .bind(("offset", i64::try_from(offset).unwrap_or(i64::MAX)))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?;
        let rows: Vec<NameRow> = response.take(0).map_err(backend)?;
        let total: Option<i64> = response.take(1).map_err(backend)?;
        Ok(SearchPage {
            names: rows.into_iter().map(|row| row.name).collect(),
            total: total.unwrap_or(0).try_into().unwrap_or(0),
        })
    }

    async fn add_owners(&self, name: &str, users: &[UserId]) -> Result<bool, StoreError> {
        self.change_owners(
            "UPDATE rmod SET owners = array::union(owners, $users)
             WHERE name = $name RETURN VALUE name",
            name,
            users,
        )
        .await
    }

    async fn remove_owners(&self, name: &str, users: &[UserId]) -> Result<bool, StoreError> {
        self.change_owners(
            "UPDATE rmod SET owners = array::complement(owners, $users)
             WHERE name = $name AND array::len(array::complement(owners, $users)) > 0
             RETURN VALUE name",
            name,
            users,
        )
        .await
    }

    async fn set_yanked(
        &self,
        name: &str,
        version: &Version,
        yanked: bool,
    ) -> Result<bool, StoreError> {
        let updated: Vec<String> = self
            .db
            .query(
                "UPDATE rmod_version SET yanked = $yanked
                 WHERE name = $name AND version = $version RETURN VALUE version",
            )
            .bind(("yanked", yanked))
            .bind(("name", name.to_owned()))
            .bind(("version", version.to_string()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(!updated.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::exercise;

    #[tokio::test]
    async fn surreal_store() {
        let db = registry_core::surreal::connect("mem://", "test", "test")
            .await
            .unwrap();
        migrate(&db).await.unwrap();
        exercise(&SurrealPackageStore::new(db)).await;
    }

    #[tokio::test]
    async fn backfills_content_hashes_of_older_versions() {
        let db = registry_core::surreal::connect("mem://", "test", "test")
            .await
            .unwrap();
        migrate(&db).await.unwrap();
        let store = SurrealPackageStore::new(db.clone());
        let blobs = registry_core::MemoryBlobStore::new();

        let manifest = "[mod]\nname = \"ui\"\nversion = \"1.0.0\"\nentry = \"ui.wasm\"\n";
        let package = rmod::Package::new(manifest.to_owned(), b"\0asm".to_vec()).unwrap();
        let archive = package.to_archive();
        let checksum = rmod::Checksum::of(&archive);
        blobs.put(&blob_key(&checksum), archive).await.unwrap();
        let mut record = crate::store::tests::record("ui", "1.0.0", "alice");
        record.checksum = checksum;
        record.content_hash = package.content_hash();
        store.publish(record).await.unwrap();
        // As published before content hashes.
        db.query("UPDATE rmod_version SET content_hash = NONE")
            .await
            .and_then(|r| r.check())
            .unwrap();
        assert!(store.versions("ui").await.is_err());

        assert_eq!(backfill_content_hashes(&db, &blobs).await.unwrap(), 1);
        let versions = store.versions("ui").await.unwrap();
        assert_eq!(versions[0].content_hash, package.content_hash());
        assert_eq!(backfill_content_hashes(&db, &blobs).await.unwrap(), 0);
    }
}
