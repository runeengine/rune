//! SurrealDB backend: connecting, schema migrations and [`SurrealAccountStore`].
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
    AccountStore, ApiToken, Identity, NewToken, ProviderSession, Session, Ticket, TokenId, User,
    UserId, scope_exists, scope_is_login,
};
use crate::auth::{Grant, Permission, TokenHash};
use crate::scopes::{Scope, ScopeMember, ScopeRole};
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use surrealdb::types::{Datetime, QueryError, SurrealValue};

mod database;
#[cfg(feature = "surrealdb-http")]
mod http;

pub use database::{Database, FromRows, Query, Response};
#[cfg(feature = "surrealdb-http")]
pub use http::HttpDatabase;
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
    /// Position in its component's list, from 1. Until the registry is 1.0.0, change the first
    /// instead of adding others. From then on, never change or reuse a released one.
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
const TOKEN_FIELDS: &str =
    "uid, user, name, hash, registry, permissions, packages, created_at, expires_at, last_used_at";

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
struct TokenRow {
    uid: String,
    user: String,
    name: String,
    hash: String,
    registry: String,
    permissions: Vec<String>,
    packages: Option<Vec<String>>,
    created_at: Datetime,
    expires_at: Option<Datetime>,
    last_used_at: Option<Datetime>,
}

impl TryFrom<TokenRow> for ApiToken {
    type Error = StoreError;

    fn try_from(row: TokenRow) -> Result<Self, StoreError> {
        let corrupt =
            |what: String| StoreError::Backend(format!("token `{}`: {what}", row.uid).into());
        let permissions = row
            .permissions
            .iter()
            .map(|p| {
                parse_permission(p).ok_or_else(|| corrupt(format!("unknown permission `{p}`")))
            })
            .collect::<Result<_, _>>()?;
        let hash = row.hash.parse().map_err(corrupt)?;
        let registry = row.registry.parse().map_err(corrupt)?;
        Ok(ApiToken {
            id: TokenId(row.uid),
            user: UserId(row.user),
            name: row.name,
            hash,
            grant: Grant {
                registry,
                permissions,
                packages: row.packages.map(|p| p.into_iter().collect()),
            },
            created_at: from_datetime(&row.created_at),
            expires_at: row.expires_at.as_ref().map(from_datetime),
            last_used_at: row.last_used_at.as_ref().map(from_datetime),
        })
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
        if self.scope(&login).await?.is_some() {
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

    async fn user(&self, id: &UserId) -> Result<Option<User>, StoreError> {
        self.find_account("uid", id.0.clone()).await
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

    async fn insert_token(&self, token: NewToken) -> Result<ApiToken, StoreError> {
        if self.user(&token.user).await?.is_none() {
            return Err(StoreError::Conflict(format!(
                "no user with id `{}`",
                token.user.0
            )));
        }
        let row = TokenRow {
            uid: new_uid(),
            user: token.user.0,
            name: token.name,
            hash: token.hash.to_string(),
            registry: token.grant.registry.to_string(),
            permissions: token
                .grant
                .permissions
                .iter()
                .map(|p| permission_name(*p).to_owned())
                .collect(),
            packages: token.grant.packages.map(|p| p.into_iter().collect()),
            created_at: to_datetime(token.created_at),
            expires_at: token.expires_at.map(to_datetime),
            last_used_at: None,
        };
        self.db
            .query("CREATE api_token CONTENT $row RETURN NONE")
            .bind(("row", row.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(write_error)?;
        row.try_into()
    }

    async fn token_by_hash(&self, hash: &TokenHash) -> Result<Option<ApiToken>, StoreError> {
        let row: Option<TokenRow> = self
            .db
            .query(format!(
                "SELECT {TOKEN_FIELDS} FROM api_token WHERE hash = $hash"
            ))
            .bind(("hash", hash.to_string()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        row.map(TryInto::try_into).transpose()
    }

    async fn tokens(&self, user: &UserId) -> Result<Vec<ApiToken>, StoreError> {
        let rows: Vec<TokenRow> = self
            .db
            .query(format!(
                "SELECT {TOKEN_FIELDS} FROM api_token WHERE user = $user ORDER BY created_at, uid"
            ))
            .bind(("user", user.0.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn revoke_token(&self, user: &UserId, id: &TokenId) -> Result<bool, StoreError> {
        let deleted: Vec<String> = self
            .db
            .query("DELETE api_token WHERE user = $user AND uid = $uid RETURN VALUE $before.uid")
            .bind(("user", user.0.clone()))
            .bind(("uid", id.0.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(!deleted.is_empty())
    }

    async fn mark_token_used(&self, id: &TokenId, at: Timestamp) -> Result<(), StoreError> {
        self.db
            .query("UPDATE api_token SET last_used_at = $at WHERE uid = $uid RETURN NONE")
            .bind(("at", to_datetime(at)))
            .bind(("uid", id.0.clone()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?;
        Ok(())
    }

    async fn insert_session(&self, session: Session) -> Result<(), StoreError> {
        let (provider, provider_session) =
            session.provider_session.map(|s| (s.provider, s.id)).unzip();
        let row = SessionRow {
            hash: session.hash.to_string(),
            user: session.user.0,
            created_at: to_datetime(session.created_at),
            expires_at: to_datetime(session.expires_at),
            provider,
            provider_session,
        };
        self.db
            .query("CREATE web_session CONTENT $row RETURN NONE")
            .bind(("row", row))
            .await
            .and_then(|r| r.check())
            .map_err(write_error)?;
        Ok(())
    }

    async fn session(
        &self,
        hash: &TokenHash,
        now: Timestamp,
    ) -> Result<Option<Session>, StoreError> {
        let row: Option<SessionRow> = self
            .db
            .query(
                "SELECT hash, user, created_at, expires_at, provider, provider_session
                 FROM web_session WHERE hash = $hash AND expires_at > $now",
            )
            .bind(("hash", hash.to_string()))
            .bind(("now", to_datetime(now)))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        row.map(TryInto::try_into).transpose()
    }

    async fn delete_session(&self, hash: &TokenHash) -> Result<(), StoreError> {
        self.db
            .query("DELETE web_session WHERE hash = $hash")
            .bind(("hash", hash.to_string()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?;
        Ok(())
    }

    async fn insert_ticket(&self, ticket: Ticket) -> Result<(), StoreError> {
        let row = TicketRow {
            hash: ticket.hash.to_string(),
            kind: ticket.kind,
            payload: ticket.payload,
            expires_at: to_datetime(ticket.expires_at),
        };
        self.db
            .query("CREATE ticket CONTENT $row RETURN NONE")
            .bind(("row", row))
            .await
            .and_then(|r| r.check())
            .map_err(write_error)?;
        Ok(())
    }

    async fn ticket(
        &self,
        hash: &TokenHash,
        kind: &str,
        now: Timestamp,
    ) -> Result<Option<Ticket>, StoreError> {
        let row: Option<TicketRow> = self
            .db
            .query(
                "SELECT hash, kind, payload, expires_at FROM ticket
                 WHERE hash = $hash AND kind = $kind AND expires_at > $now",
            )
            .bind(("hash", hash.to_string()))
            .bind(("kind", kind.to_owned()))
            .bind(("now", to_datetime(now)))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        row.map(TryInto::try_into).transpose()
    }

    async fn take_ticket(
        &self,
        hash: &TokenHash,
        kind: &str,
        now: Timestamp,
    ) -> Result<Option<Ticket>, StoreError> {
        // Deleting returns the ticket, so that two requests cannot both use it.
        let rows: Vec<TicketRow> = self
            .db
            .query(
                "DELETE ticket WHERE hash = $hash AND kind = $kind RETURN BEFORE;
                 DELETE ticket WHERE expires_at <= $now;",
            )
            .bind(("hash", hash.to_string()))
            .bind(("kind", kind.to_owned()))
            .bind(("now", to_datetime(now)))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        let ticket: Option<Ticket> = rows.into_iter().next().map(TryInto::try_into).transpose()?;
        Ok(ticket.filter(|t| t.expires_at > now))
    }

    async fn scope(&self, name: &str) -> Result<Option<Scope>, StoreError> {
        let row: Option<ScopeRow> = self
            .db
            .query("SELECT name, members, admins, created_at FROM package_scope WHERE name = $name")
            .bind(("name", name.to_owned()))
            .await
            .and_then(|r| r.check())
            .map_err(backend)?
            .take(0)
            .map_err(backend)?;
        Ok(row.map(Into::into))
    }

    async fn create_scope(
        &self,
        name: &str,
        creator: &UserId,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        if self.scope(name).await?.is_some() {
            return Err(scope_exists(name));
        }
        // An account's login is claimed already.
        let claim = match self.user_by_login(name).await? {
            Some(user) if user.id != *creator => return Err(scope_is_login(name)),
            Some(_) => "",
            None => "CREATE claimed_name SET name = $row.name RETURN NONE;",
        };
        let row = ScopeRow {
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
    name: String,
    members: Vec<String>,
    /// Those of `members` who are admins.
    admins: Vec<String>,
    created_at: Datetime,
}

impl From<ScopeRow> for Scope {
    fn from(row: ScopeRow) -> Self {
        let role = |user: &String| match row.admins.contains(user) {
            true => ScopeRole::Admin,
            false => ScopeRole::Member,
        };
        let members = row.members.iter().map(|user| ScopeMember {
            user: UserId(user.clone()),
            role: role(user),
        });
        Scope {
            members: members.collect(),
            name: row.name,
        }
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct SessionRow {
    hash: String,
    user: String,
    created_at: Datetime,
    expires_at: Datetime,
    provider: Option<String>,
    provider_session: Option<String>,
}

impl TryFrom<SessionRow> for Session {
    type Error = StoreError;

    fn try_from(row: SessionRow) -> Result<Self, StoreError> {
        Ok(Session {
            hash: row
                .hash
                .parse()
                .map_err(|e: String| StoreError::Backend(e.into()))?,
            user: UserId(row.user),
            created_at: from_datetime(&row.created_at),
            expires_at: from_datetime(&row.expires_at),
            provider_session: row
                .provider
                .zip(row.provider_session)
                .map(|(provider, id)| ProviderSession { provider, id }),
        })
    }
}

#[derive(Debug, Clone, SurrealValue)]
struct TicketRow {
    hash: String,
    kind: String,
    payload: String,
    expires_at: Datetime,
}

impl TryFrom<TicketRow> for Ticket {
    type Error = StoreError;

    fn try_from(row: TicketRow) -> Result<Self, StoreError> {
        Ok(Ticket {
            hash: row
                .hash
                .parse()
                .map_err(|e: String| StoreError::Backend(e.into()))?,
            kind: row.kind,
            payload: row.payload,
            expires_at: from_datetime(&row.expires_at),
        })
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

fn permission_name(permission: Permission) -> &'static str {
    match permission {
        Permission::PublishNew => "publish_new",
        Permission::PublishUpdate => "publish_update",
        Permission::Yank => "yank",
        Permission::ManageScopes => "manage_scopes",
    }
}

fn parse_permission(name: &str) -> Option<Permission> {
    [
        Permission::PublishNew,
        Permission::PublishUpdate,
        Permission::Yank,
        Permission::ManageScopes,
    ]
    .into_iter()
    .find(|permission| permission_name(*permission) == name)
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
    use crate::accounts::{authenticate, issue_token};
    use crate::auth::{RegistryKind, TokenSecret};
    use jiff::ToSpan;

    const MODS: RegistryKind = RegistryKind::Rmod;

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
    async fn accounts_sessions_and_tickets() {
        let store = store().await;
        crate::accounts::exercise(&store).await;
        let alice = store.user_by_login("alice").await.unwrap().unwrap();
        assert_eq!(store.user(&alice.id).await.unwrap(), Some(alice));
    }

    #[tokio::test]
    async fn scopes() {
        crate::accounts::exercise_scopes(&store().await).await;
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

    #[tokio::test]
    async fn tokens_authenticate_until_revoked_or_expired() {
        let store = store().await;
        let now = now();
        let user = store
            .sign_in(github("1"), "alice".into(), now)
            .await
            .unwrap();

        let grant = Grant {
            registry: RegistryKind::Rpak,
            permissions: [Permission::PublishUpdate, Permission::Yank].into(),
            packages: Some(["ui".to_owned()].into()),
        };
        let (token, secret) = issue_token(&store, &user.id, "laptop".into(), grant, now, None)
            .await
            .unwrap();
        assert_eq!(
            authenticate(&store, MODS, &secret, now).await.unwrap(),
            None
        );
        let found = authenticate(&store, RegistryKind::Rpak, &secret, now).await;
        let (found_user, found_token) = found.unwrap().unwrap();
        assert_eq!(found_user, user);
        assert_eq!(found_token, token);
        assert_eq!(
            store.tokens(&user.id).await.unwrap()[0].last_used_at,
            Some(now)
        );

        let other = store.sign_in(github("2"), "bob".into(), now).await.unwrap();
        assert!(!store.revoke_token(&other.id, &token.id).await.unwrap());
        assert!(store.revoke_token(&user.id, &token.id).await.unwrap());
        assert_eq!(
            authenticate(&store, MODS, &secret, now).await.unwrap(),
            None
        );
        assert!(store.tokens(&user.id).await.unwrap().is_empty());

        let expires_at = now + 1.hour();
        let (_, secret) = issue_token(
            &store,
            &user.id,
            "ci".into(),
            Grant::full(MODS),
            now,
            Some(expires_at),
        )
        .await
        .unwrap();
        assert!(
            authenticate(&store, MODS, &secret, now)
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(
            authenticate(&store, MODS, &secret, expires_at)
                .await
                .unwrap(),
            None
        );

        let unknown = TokenSecret::generate(MODS);
        assert_eq!(
            authenticate(&store, MODS, &unknown, now).await.unwrap(),
            None
        );

        let missing_user = UserId("missing".into());
        let err = issue_token(
            &store,
            &missing_user,
            "x".into(),
            Grant::full(MODS),
            now,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, StoreError::Conflict(_)), "{err}");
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
