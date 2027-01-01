//! SurrealDB backend: connecting, schema migrations, [`SurrealAccountStore`] and
//! [`SurrealSiteStore`].
//!
//! Registries [`connect`] through the SDK, so the engine is chosen at run time by the
//! endpoint: `mem://` (tests), `surrealkv://<dir>` (embedded, for self-hosting with nothing
//! else to run), `ws://<host>` or `http://<host>` (a SurrealDB server). Each engine must be
//! enabled with the matching `surrealdb` feature (`kv-mem`, `kv-surrealkv`, `protocol-ws`,
//! `protocol-http`) by the binary.
//!
//! Records are identified by a `uid` field generated here rather than by SurrealDB record
//! ids, so that ids stay plain strings outside the database.

use crate::StoreError;
use crate::accounts::{
    AccountDirectory, AccountStore, Identity, User, UserId, scope_exists, scope_is_login,
};
use crate::scopes::{Scope, ScopeAccess, ScopeId, ScopeMember, ScopeRole};
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use surrealdb::types::{Datetime, QueryError, SurrealValue};

mod database;
#[cfg(feature = "surrealdb-http")]
mod http;
mod site;

pub use database::{Database, FromRows, Query, Response};
#[cfg(feature = "surrealdb-http")]
pub use http::HttpDatabase;
pub use site::SurrealSiteStore;
pub use surrealdb;

/// A user of the database itself (`DEFINE USER ... ON DATABASE`), which servers ask for.
#[derive(Clone)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// Connects to `endpoint` and selects `namespace` and `database`, signing in with
/// `credentials` if any. Embedded databases need none.
pub async fn connect(
    endpoint: &str,
    namespace: &str,
    database: &str,
    credentials: Option<Credentials>,
) -> Result<Database, StoreError> {
    let db = surrealdb::engine::any::connect(endpoint)
        .await
        .map_err(backend)?;
    if let Some(Credentials { username, password }) = credentials {
        db.signin(surrealdb::opt::auth::Database {
            namespace: namespace.to_owned(),
            database: database.to_owned(),
            username,
            password,
        })
        .await
        .map_err(backend)?;
    }
    db.use_ns(namespace)
        .use_db(database)
        .await
        .map_err(backend)?;
    Ok(db.into())
}

/// A schema change, applied once and recorded in the `_migration` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    /// Position in its component's list, from 1. Until the Rune runtime is 1.0.0, change the
    /// first instead of adding others. From then on, never change or reuse a released one.
    pub version: u32,
    pub name: &'static str,
    /// SurrealQL to run, in the same transaction as recording the migration.
    pub sql: &'static str,
}

impl Migration {
    /// SHA-256 of the SQL, recorded with the migration to tell whether it changed since. Lines
    /// of comments, blank lines and indentation do not count, as they change nothing in the
    /// database.
    fn hash(&self) -> String {
        let mut hasher = Sha256::new();
        for line in self.sql.lines().map(str::trim) {
            if !line.is_empty() && !line.starts_with("--") {
                hasher.update(line);
                hasher.update("\n");
            }
        }
        crate::auth::hex(&hasher.finalize())
    }
}

/// Migrations of the tables defined by this crate (accounts, tokens, scopes, sessions and tickets).
pub const MIGRATIONS: &[Migration] = &[Migration {
    version: 1,
    name: "accounts, api tokens, scopes, sessions and tickets",
    sql: include_str!("surreal/0001_accounts.surql"),
}];

/// Component name under which [`MIGRATIONS`] are recorded.
pub const COMPONENT: &str = "registry_core";

const MIGRATION_TABLE: &str = "
    DEFINE TABLE IF NOT EXISTS _migration SCHEMAFULL;
    DEFINE FIELD IF NOT EXISTS component ON _migration TYPE string;
    DEFINE FIELD IF NOT EXISTS version ON _migration TYPE int;
    DEFINE FIELD IF NOT EXISTS name ON _migration TYPE string;
    DEFINE FIELD IF NOT EXISTS hash ON _migration TYPE option<string>;
    DEFINE FIELD IF NOT EXISTS applied_at ON _migration TYPE datetime;
    DEFINE INDEX IF NOT EXISTS _migration_version ON _migration FIELDS component, version UNIQUE;
";

#[derive(Debug, Clone, SurrealValue)]
struct AppliedRow {
    version: i64,
    /// Missing if applied before hashes were recorded.
    hash: Option<String>,
}

/// Applies the migrations of `component` that the database does not have yet, in order.
///
/// Each registry runs this crate's [`MIGRATIONS`] under [`COMPONENT`], then its own under
/// its own component name. Fails, changing nothing, if a migration the database has is not the
/// one in `migrations` anymore, so that the database has to be made anew, or if it has newer
/// ones, which means it was last used by a newer registry.
pub async fn migrate(
    db: &Database,
    component: &str,
    migrations: &[Migration],
) -> Result<(), StoreError> {
    let in_order = migrations
        .iter()
        .enumerate()
        .all(|(i, m)| m.version as usize == i + 1);
    assert!(
        in_order,
        "migrations of `{component}` must be numbered 1, 2, 3, ... in order"
    );

    db.query(MIGRATION_TABLE)
        .await
        .and_then(|r| r.check())
        .map_err(backend)?;
    let applied: Vec<AppliedRow> = db
        .query("SELECT version, hash FROM _migration WHERE component = $component")
        .bind(("component", component.to_owned()))
        .await
        .and_then(|r| r.check())
        .map_err(backend)?
        .take(0)
        .map_err(backend)?;
    let changed = migrations.iter().find(|migration| {
        applied.iter().any(|row| {
            row.version == i64::from(migration.version) && row.hash != Some(migration.hash())
        })
    });
    if let Some(migration) = changed {
        return Err(StoreError::Backend(
            format!(
                "the database was made with another version of the schema: migration {} ({}) of \
                 `{component}` has changed since. Such changes are not migrated: use a new \
                 database, or the version of the registry that made this one",
                migration.version, migration.name
            )
            .into(),
        ));
    }
    let applied = applied.iter().map(|row| row.version).max().unwrap_or(0);
    if applied > migrations.len() as i64 {
        return Err(StoreError::Backend(
            format!(
                "the database has migration {applied} of `{component}`, but this registry only \
                 knows {}; it was last used by a newer registry",
                migrations.len()
            )
            .into(),
        ));
    }

    for migration in &migrations[applied as usize..] {
        let sql = format!(
            "BEGIN TRANSACTION;
             {}
             CREATE _migration SET component = $component, version = $version, name = $name,
                 hash = $hash, applied_at = time::now() RETURN NONE;
             COMMIT TRANSACTION;",
            migration.sql
        );
        db.query(sql)
            .bind(("component", component.to_owned()))
            .bind(("version", i64::from(migration.version)))
            .bind(("name", migration.name.to_owned()))
            .bind(("hash", migration.hash()))
            .await
            .and_then(|r| r.check())
            .map_err(|e| {
                StoreError::Backend(
                    format!(
                        "migration {} ({}) of `{component}` failed: {e}",
                        migration.version, migration.name
                    )
                    .into(),
                )
            })?;
    }
    Ok(())
}

/// [`AccountStore`] in SurrealDB. Run [`migrate`] with [`MIGRATIONS`] first.
#[derive(Debug, Clone)]
pub struct SurrealAccountStore {
    db: Database,
}

impl SurrealAccountStore {
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

const ACCOUNT_FIELDS: &str = "uid, provider, subject, login, created_at";
#[derive(Debug, Clone, SurrealValue)]
struct AccountRow {
    uid: String,
    provider: String,
    subject: String,
    login: String,
    created_at: Datetime,
}

impl From<AccountRow> for User {
    fn from(row: AccountRow) -> Self {
        User {
            id: UserId(row.uid),
            identity: Identity {
                provider: row.provider,
                subject: row.subject,
            },
            login: row.login,
            created_at: from_datetime(&row.created_at),
        }
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct LoginRow {
    uid: String,
    login: String,
}

fn logins(rows: Vec<LoginRow>) -> HashMap<UserId, String> {
    let login = |row: LoginRow| (UserId(row.uid), row.login);
    rows.into_iter().map(login).collect()
}

impl AccountDirectory for SurrealAccountStore {
    async fn logins(&self, ids: &[UserId]) -> Result<HashMap<UserId, String>, StoreError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids: Vec<String> = ids.iter().map(|id| id.0.clone()).collect();
        let rows = self
            .db
            .query("SELECT uid, login FROM account WHERE uid IN $ids")
            .bind(("ids", ids))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(logins(rows))
    }

    async fn scope(&self, name: &str) -> Result<Option<Scope>, StoreError> {
        // One request for both, as a database may be far away. The members are put in a
        // parameter for the index of `uid` to be used.
        let mut response = self
            .db
            .query(
                "LET $scopes = SELECT uid, name, members, admins, created_at FROM package_scope
                     WHERE name = $name;
                 LET $ids = array::flatten($scopes.members);
                 SELECT * FROM $scopes;
                 SELECT uid, login FROM account WHERE uid IN $ids;",
            )
            .bind(("name", name.to_owned()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?;
        let row: Option<ScopeRow> = response.take(2).map_err(backend)?;
        let logins = logins(response.take(3).map_err(backend)?);
        Ok(row.map(|row| row.into_scope(&logins)))
    }

    async fn scope_access(
        &self,
        name: &str,
        user: &UserId,
    ) -> Result<Option<ScopeAccess>, StoreError> {
        let mut response = self
            .db
            .query(
                "SELECT uid, name, members, admins, created_at FROM package_scope WHERE name = $name;
                 SELECT uid, login FROM account WHERE uid = $user;",
            )
            .bind(("name", name.to_owned()))
            .bind(("user", user.0.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?;
        let row: Option<ScopeRow> = response.take(0).map_err(backend)?;
        let mut logins = logins(response.take(1).map_err(backend)?);
        Ok(row.map(|row| ScopeAccess {
            scope: ScopeId(row.uid.clone()),
            role: row.role(&user.0),
            login: logins.remove(user),
        }))
    }
}

impl AccountStore for SurrealAccountStore {
    async fn instance_id(&self) -> Result<String, StoreError> {
        let id: Option<String> = self
            .db
            .query("SELECT VALUE instance_id FROM ONLY registry_instance:this")
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        id.ok_or_else(|| StoreError::Backend("the registry instance is missing".into()))
    }

    async fn sign_in(
        &self,
        identity: Identity,
        login: String,
        now: Timestamp,
    ) -> Result<User, StoreError> {
        if let Some(user) = self.user_by_identity(&identity).await? {
            return Ok(user);
        }
        if self.user_by_login(&login).await?.is_some() {
            return Err(StoreError::Conflict(format!("login `{login}` is taken")));
        }
        if self.scope_is_made(&login).await? {
            return Err(StoreError::Conflict(format!(
                "login `{login}` is taken by the scope `@{login}`"
            )));
        }
        let row = AccountRow {
            uid: new_uid(),
            provider: identity.provider,
            subject: identity.subject,
            login,
            created_at: to_datetime(now),
        };
        // The unique indexes catch a concurrent sign-in of the same identity or login, and a
        // scope made at the same time with the login as its name.
        self.db
            .query(
                "BEGIN TRANSACTION;
                 CREATE claimed_name SET name = $row.login RETURN NONE;
                 CREATE account CONTENT $row RETURN NONE;
                 COMMIT TRANSACTION;",
            )
            .bind(("row", row.clone()))
            .await
            .map_err(write_error)
            .and_then(check_transaction)?;
        Ok(row.into())
    }

    async fn user_by_identity(&self, identity: &Identity) -> Result<Option<User>, StoreError> {
        let row: Option<AccountRow> = self
            .db
            .query(format!(
                "SELECT {ACCOUNT_FIELDS} FROM account WHERE provider = $provider AND subject = $subject"
            ))
            .bind(("provider", identity.provider.clone()))
            .bind(("subject", identity.subject.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(row.map(Into::into))
    }

    async fn user_by_login(&self, login: &str) -> Result<Option<User>, StoreError> {
        self.find_account("login", login.to_owned()).await
    }

    async fn users(&self) -> Result<Vec<User>, StoreError> {
        let rows: Vec<AccountRow> = self
            .db
            .query(format!(
                "SELECT {ACCOUNT_FIELDS} FROM account ORDER BY login"
            ))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    async fn create_scope(
        &self,
        name: &str,
        creator: &UserId,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        if self.scope_is_made(name).await? {
            return Err(scope_exists(name));
        }
        // An account's login is claimed already.
        let claim = match self.user_by_login(name).await? {
            Some(user) if user.id != *creator => return Err(scope_is_login(name)),
            Some(_) => "",
            None => "CREATE claimed_name SET name = $row.name RETURN NONE;",
        };
        let row = ScopeRow {
            uid: new_uid(),
            name: name.to_owned(),
            members: vec![creator.0.clone()],
            admins: vec![creator.0.clone()],
            created_at: to_datetime(now),
        };
        // The unique indexes catch a scope or an account made with the name at the same time.
        self.db
            .query(format!(
                "BEGIN TRANSACTION;
                 {claim}
                 CREATE package_scope CONTENT $row RETURN NONE;
                 COMMIT TRANSACTION;"
            ))
            .bind(("row", row))
            .await
            .map_err(write_error)
            .and_then(check_transaction)?;
        Ok(())
    }

    async fn scopes_of(&self, user: &UserId) -> Result<Vec<(String, ScopeRole)>, StoreError> {
        let rows: Vec<ScopeRow> = self
            .db
            .query(
                "SELECT uid, name, members, admins, created_at FROM package_scope
                 WHERE members CONTAINS $user ORDER BY name",
            )
            .bind(("user", user.0.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        let scope = |row: ScopeRow| Some((row.role(&user.0)?, row.name));
        let scopes = rows.into_iter().filter_map(scope);
        Ok(scopes.map(|(role, name)| (name, role)).collect())
    }

    async fn add_scope_members(
        &self,
        name: &str,
        users: &[UserId],
        role: ScopeRole,
    ) -> Result<bool, StoreError> {
        let admins = match role {
            ScopeRole::Member => "",
            ScopeRole::Admin => ", admins = array::union(admins, $users)",
        };
        self.change_scope(
            &format!(
                "UPDATE package_scope SET members = array::union(members, $users){admins}
                 WHERE name = $name RETURN VALUE name"
            ),
            name,
            users,
        )
        .await
    }

    async fn remove_scope_members(&self, name: &str, users: &[UserId]) -> Result<bool, StoreError> {
        self.change_scope(
            "UPDATE package_scope SET members = array::complement(members, $users),
                 admins = array::complement(admins, $users)
             WHERE name = $name AND array::len(array::complement(admins, $users)) > 0
             RETURN VALUE name",
            name,
            users,
        )
        .await
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct ScopeRow {
    uid: String,
    name: String,
    members: Vec<String>,
    /// Those of `members` who are admins.
    admins: Vec<String>,
    created_at: Datetime,
}

impl ScopeRow {
    fn role(&self, user: &String) -> Option<ScopeRole> {
        if self.admins.contains(user) {
            Some(ScopeRole::Admin)
        } else {
            self.members.contains(user).then_some(ScopeRole::Member)
        }
    }

    fn into_scope(self, logins: &HashMap<UserId, String>) -> Scope {
        let member = |id: &String| {
            let user = UserId(id.clone());
            Some(ScopeMember {
                login: logins.get(&user).cloned(),
                role: self.role(id)?,
                user,
            })
        };
        Scope {
            id: ScopeId(self.uid.clone()),
            members: self.members.iter().filter_map(member).collect(),
            name: self.name,
        }
    }
}

impl SurrealAccountStore {
    /// Runs `query`, which changes the scope `$name` by `$users` and returns the names of the
    /// scopes it changed. Returns whether there was one.
    async fn change_scope(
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
            .map_err(write_error)?
            .take(0)
            .map_err(backend)?;
        Ok(!changed.is_empty())
    }

    async fn scope_is_made(&self, name: &str) -> Result<bool, StoreError> {
        let names: Vec<String> = self
            .db
            .query("SELECT VALUE name FROM package_scope WHERE name = $name")
            .bind(("name", name.to_owned()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(!names.is_empty())
    }

    async fn find_account(&self, field: &str, value: String) -> Result<Option<User>, StoreError> {
        let row: Option<AccountRow> = self
            .db
            .query(format!(
                "SELECT {ACCOUNT_FIELDS} FROM account WHERE {field} = $value"
            ))
            .bind(("value", value))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(row.map(Into::into))
    }
}

/// A SurrealDB error as a store error.
pub fn backend(error: surrealdb::Error) -> StoreError {
    StoreError::Backend(Box::new(error))
}

/// Like [`backend`], but a unique index violation (such as an earlier write of the same unique
/// value) is a conflict, and so is a write of the same record at the same time.
pub fn write_error(error: surrealdb::Error) -> StoreError {
    if error.is_already_exists() {
        StoreError::Conflict(error.message().to_owned())
    } else if matches!(error.query_details(), Some(QueryError::TransactionConflict)) {
        StoreError::Conflict("someone else changed this at the same time; try again".to_owned())
    } else {
        backend(error)
    }
}

/// Checks the response to a query that is one transaction, with errors as [`write_error`] gives
/// them. When a statement fails, the others and the commit fail for that reason: a unique value
/// that exists already is looked for first, then anything that says more than "not executed".
fn check_transaction(response: Response) -> Result<(), StoreError> {
    let says_little = |e: &surrealdb::Error| {
        let not_executed = matches!(e.query_details(), Some(QueryError::NotExecuted));
        (!e.is_already_exists(), not_executed)
    };
    match response.into_errors().min_by_key(says_little) {
        Some(error) => Err(write_error(error)),
        None => Ok(()),
    }
}

/// A random identifier for a new record.
pub fn new_uid() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system random number generator is available");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A timestamp as a SurrealDB datetime.
pub fn to_datetime(timestamp: Timestamp) -> Datetime {
    let nanos = timestamp.as_nanosecond();
    let seconds = nanos.div_euclid(1_000_000_000) as i64;
    let subsec = nanos.rem_euclid(1_000_000_000) as u32;
    Datetime::from_timestamp(seconds, subsec).expect("jiff timestamps fit in a SurrealDB datetime")
}

/// A SurrealDB datetime as a timestamp.
pub fn from_datetime(datetime: &Datetime) -> Timestamp {
    let nanos = i128::from(datetime.timestamp()) * 1_000_000_000
        + i128::from(datetime.timestamp_subsec_nanos());
    Timestamp::from_nanosecond(nanos).expect("SurrealDB datetimes fit in a jiff timestamp")
}

#[cfg(test)]
mod tests {
    use super::*;
    async fn store() -> SurrealAccountStore {
        let db = connect("mem://", "test", "test", None).await.unwrap();
        migrate(&db, COMPONENT, MIGRATIONS).await.unwrap();
        SurrealAccountStore::new(db)
    }

    fn github(subject: &str) -> Identity {
        Identity {
            provider: "github".into(),
            subject: subject.into(),
        }
    }

    /// A timestamp with microsecond precision, which survives a round trip unchanged.
    fn now() -> Timestamp {
        Timestamp::from_microsecond(Timestamp::now().as_microsecond()).unwrap()
    }

    #[tokio::test]
    async fn migrations_are_idempotent() {
        let db = connect("mem://", "test", "test", None).await.unwrap();
        migrate(&db, COMPONENT, MIGRATIONS).await.unwrap();
        migrate(&db, COMPONENT, MIGRATIONS).await.unwrap();

        // A database migrated further than this registry knows is refused.
        let later: Vec<Migration> = MIGRATIONS
            .iter()
            .copied()
            .chain([Migration {
                version: MIGRATIONS.len() as u32 + 1,
                name: "later",
                sql: "DEFINE TABLE later SCHEMAFULL;",
            }])
            .collect();
        migrate(&db, COMPONENT, &later).await.unwrap();
        let err = migrate(&db, COMPONENT, MIGRATIONS).await.unwrap_err();
        assert!(err.to_string().contains("newer registry"), "{err}");
    }

    #[tokio::test]
    async fn databases_of_changed_migrations_are_refused() {
        let migration = |sql| Migration {
            version: 1,
            name: "first",
            sql,
        };
        const SQL: &str = "-- Things.\nDEFINE TABLE thing SCHEMAFULL;\n";
        let db = connect("mem://", "test", "test", None).await.unwrap();
        migrate(&db, "test", &[migration(SQL)]).await.unwrap();

        // Comments and layout change nothing in the database.
        let same = "-- Other words.\r\n\r\n  DEFINE TABLE thing SCHEMAFULL;";
        migrate(&db, "test", &[migration(same)]).await.unwrap();

        let refused = async |sql| {
            let err = migrate(&db, "test", &[migration(sql)]).await.unwrap_err();
            assert!(err.to_string().contains("use a new database"), "{err}");
        };
        refused("DEFINE TABLE thing SCHEMALESS;").await;
        migrate(&db, "test", &[migration(SQL)]).await.unwrap();

        // As applied before hashes were recorded, with others that no longer exist.
        db.query(
            "UPDATE _migration UNSET hash;
             CREATE _migration SET component = 'test', version = 2, name = 'second',
                 applied_at = time::now();",
        )
        .await
        .and_then(|r| r.check())
        .unwrap();
        refused(SQL).await;
    }

    #[tokio::test]
    async fn failed_migrations_are_not_recorded() {
        let db = connect("mem://", "test", "test", None).await.unwrap();
        const BROKEN: &[Migration] = &[Migration {
            version: 1,
            name: "broken",
            sql: "DEFINE TABLE half_done SCHEMAFULL; THROW 'broken';",
        }];
        migrate(&db, "broken", BROKEN).await.unwrap_err();
        // The whole migration was rolled back.
        let tables: Vec<Vec<String>> = db
            .query("RETURN [object::keys((INFO FOR DB).tables)]")
            .await
            .unwrap()
            .take(0)
            .unwrap();
        let tables = tables.concat();
        assert!(tables.contains(&"_migration".to_owned()), "{tables:?}");
        assert!(!tables.contains(&"half_done".to_owned()), "{tables:?}");
        const FIXED: &[Migration] = &[Migration {
            version: 1,
            name: "fixed",
            sql: "DEFINE TABLE fixed SCHEMAFULL;",
        }];
        migrate(&db, "broken", FIXED).await.unwrap();
    }

    #[tokio::test]
    async fn accounts() {
        crate::accounts::exercise(&store().await).await;
    }

    #[tokio::test]
    async fn scopes() {
        crate::accounts::exercise_scopes(&store().await).await;
    }

    #[tokio::test]
    async fn logins_are_found_by_index() {
        let store = store().await;
        let explain = "LET $ids = ['a', 'b'];
             SELECT uid, login FROM account WHERE uid IN $ids EXPLAIN;";
        let plan = store.db.query(explain).await.unwrap().check().unwrap();
        let plan = format!("{plan:?}");
        assert!(plan.contains("account_uid"), "{plan}");
    }

    #[tokio::test]
    async fn names_made_at_the_same_time_are_not_shared() {
        let store = store().await;
        let alice = store.sign_in(github("1"), "alice".into(), now()).await;
        let alice = alice.unwrap().id;
        for n in 0..10 {
            let name = format!("acme-{n}");
            let subject = format!("other-{n}");
            let (account, scope) = tokio::join!(
                store.sign_in(github(&subject), name.clone(), now()),
                store.create_scope(&name, &alice, now()),
            );
            assert!(account.is_err() || scope.is_err(), "{name}");
        }

        // As when either is made after the other looked for it: a conflict, not a failure.
        let claimed = "CREATE claimed_name SET name = 'late'";
        store.db.query(claimed).await.unwrap().check().unwrap();
        let account = store.sign_in(github("late"), "late".into(), now()).await;
        assert!(matches!(account, Err(StoreError::Conflict(_))));
        assert_eq!(store.user_by_login("late").await.unwrap(), None);
        let scope = store.create_scope("late", &alice, now()).await;
        assert!(matches!(scope, Err(StoreError::Conflict(_))));
        assert_eq!(store.scope("late").await.unwrap(), None);
        // Here it is the second statement of the transaction that fails.
        let accounts = tokio::join!(
            store.sign_in(github("same"), "one".into(), now()),
            store.sign_in(github("same"), "two".into(), now()),
        );
        for account in [accounts.0, accounts.1] {
            assert!(
                matches!(account, Ok(_) | Err(StoreError::Conflict(_))),
                "{account:?}"
            );
        }
    }

    #[test]
    fn datetimes_round_trip() {
        for ts in [
            Timestamp::UNIX_EPOCH,
            Timestamp::from_nanosecond(-500_000_000).unwrap(),
            Timestamp::new(1_800_000_000, 123_456_789).unwrap(),
        ] {
            assert_eq!(from_datetime(&to_datetime(ts)), ts);
        }
    }
}
