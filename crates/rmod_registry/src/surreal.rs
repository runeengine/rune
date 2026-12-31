//! [`PackageStore`] in SurrealDB, and the registry's schema migrations.

use crate::store::{
    PackageStore, PublishError, Schemas, SearchPage, VersionRecord, YankError, canonical_name,
};
use registry_core::surreal::surrealdb::types::{Datetime, SurrealValue};
use registry_core::surreal::{Database, Migration};
use registry_core::surreal::{backend, from_datetime, to_datetime, write_error};
use registry_core::{ScopeId, StoreError, UserId};
use semver::{BuildMetadata, Version};
use std::collections::BTreeMap;

/// Component name under which [`MIGRATIONS`] are recorded.
pub const COMPONENT: &str = "rmod_registry";

/// Migrations of the tables of mods and their versions.
pub const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "mods and versions",
    sql: include_str!("surreal/0001_mods.surql"),
}];

/// Applies `registry_core`'s migrations, then this registry's.
pub async fn migrate(db: &Database) -> Result<(), StoreError> {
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
    db: Database,
}

impl SurrealPackageStore {
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct ModRow {
    name: String,
    canonical: String,
    scope: String,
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
    content_hash: String,
    size: i64,
    yanked: bool,
    published_at: Datetime,
    published_by: String,
    /// The schemas are only written with a row: they are not in [`VERSION_FIELDS`], as they can be large.
    config_schema: Option<String>,
    component_schemas: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, SurrealValue)]
struct SchemasRow {
    config_schema: Option<String>,
    component_schemas: BTreeMap<String, String>,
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
            content_hash: record.content_hash.to_string(),
            size: i64::try_from(record.size).expect("archives are smaller than 2^63 bytes"),
            yanked: record.yanked,
            published_at: to_datetime(record.published_at),
            published_by: record.published_by.0.clone(),
            config_schema: None,
            component_schemas: None,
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
struct ModScopeRow {
    name: String,
    scope: String,
}

#[derive(Debug, Clone, SurrealValue)]
struct NameRow {
    name: String,
}

/// `version` without build metadata, which publishing ignores.
fn version_key(version: &Version) -> String {
    Version {
        build: BuildMetadata::EMPTY,
        ..version.clone()
    }
    .to_string()
}

impl PackageStore for SurrealPackageStore {
    async fn versions_of(&self, names: &[String]) -> Result<Vec<Vec<VersionRecord>>, StoreError> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let rows: Vec<VersionRow> = self
            .db
            .query(format!(
                "SELECT {VERSION_FIELDS} FROM rmod_version WHERE name IN $names"
            ))
            .bind(("names", names.to_vec()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        let mut versions = vec![Vec::new(); names.len()];
        for row in rows {
            let record = VersionRecord::try_from(row)?;
            if let Some(i) = names.iter().position(|name| name == record.name()) {
                versions[i].push(record);
            }
        }
        for versions in &mut versions {
            versions.sort_by(|a, b| a.version().cmp(b.version()));
        }
        Ok(versions)
    }

    async fn publish(
        &self,
        record: VersionRecord,
        schemas: Schemas,
        scope: &ScopeId,
    ) -> Result<(), PublishError> {
        let name = record.name().to_owned();
        let canonical = canonical_name(&name);
        let existing: Option<ModScopeRow> = self
            .db
            .query("SELECT name, scope FROM rmod WHERE canonical = $canonical")
            .bind(("canonical", canonical.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        let row = VersionRow {
            config_schema: schemas.config,
            component_schemas: Some(schemas.components),
            ..VersionRow::from(&record)
        };
        match existing {
            Some(existing) if existing.name != name => Err(PublishError::NameTaken {
                existing: existing.name,
            }),
            Some(existing) if existing.scope != scope.0 => Err(PublishError::OtherScope),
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
                    scope: scope.0.clone(),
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

    async fn schemas(&self, name: &str, version: &Version) -> Result<Schemas, StoreError> {
        let rows: Vec<SchemasRow> = self
            .db
            .query(
                "SELECT config_schema, component_schemas FROM rmod_version
                 WHERE name = $name AND version_key = $version_key",
            )
            .bind(("name", name.to_owned()))
            .bind(("version_key", version_key(version)))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        let row = rows.into_iter().next();
        Ok(row.map_or_else(Schemas::default, |row| Schemas {
            config: row.config_schema,
            components: row.component_schemas,
        }))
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

    async fn set_yanked(
        &self,
        name: &str,
        version: &Version,
        yanked: bool,
        scope: &ScopeId,
    ) -> Result<(), YankError> {
        let mut response = self
            .db
            .query(
                "LET $scopes = SELECT VALUE scope FROM rmod WHERE name = $name;
                 RETURN $scopes;
                 UPDATE rmod_version SET yanked = $yanked
                 WHERE name = $name AND version = $version AND $scopes = [$scope]
                 RETURN VALUE version;",
            )
            .bind(("yanked", yanked))
            .bind(("name", name.to_owned()))
            .bind(("version", version.to_string()))
            .bind(("scope", scope.0.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?;
        let scopes: Vec<String> = response.take(1).map_err(backend)?;
        let updated: Vec<String> = response.take(2).map_err(backend)?;
        if scopes.first().is_some_and(|of| *of != scope.0) {
            Err(YankError::OtherScope)
        } else if updated.is_empty() {
            Err(YankError::NoVersion)
        } else {
            Ok(())
        }
    }
}

#[cfg(all(test, feature = "embedded"))]
mod tests {
    use super::*;
    use crate::store::tests::exercise;

    #[tokio::test]
    async fn surreal_store() {
        let db = registry_core::surreal::connect("mem://", "test", "test", None)
            .await
            .unwrap();
        migrate(&db).await.unwrap();
        exercise(&SurrealPackageStore::new(db)).await;
    }
}
