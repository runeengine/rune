//! [`SurrealSiteStore`].

use super::{Database, backend, from_datetime, new_uid, to_datetime, write_error};
use crate::StoreError;
use crate::accounts::UserId;
use crate::auth::{Grant, Permission, TokenHash};
use crate::site::{ApiToken, NewToken, ProviderSession, Session, SiteStore, Ticket, TokenId};
use jiff::Timestamp;
use surrealdb::types::{Datetime, SurrealValue};

/// [`SiteStore`] in SurrealDB. Run [`migrate`](super::migrate) with
/// [`MIGRATIONS`](super::MIGRATIONS) first.
#[derive(Debug, Clone)]
pub struct SurrealSiteStore {
    db: Database,
}

impl SurrealSiteStore {
    pub fn new(db: Database) -> Self {
        Self { db }
    }
}

const TOKEN_FIELDS: &str =
    "uid, user, name, hash, registry, permissions, packages, created_at, expires_at, last_used_at";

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

impl SiteStore for SurrealSiteStore {
    async fn insert_token(&self, token: NewToken) -> Result<ApiToken, StoreError> {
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
            login: session.login,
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
                "SELECT hash, user, login, created_at, expires_at, provider, provider_session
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
}

#[derive(Debug, Clone, SurrealValue)]
struct SessionRow {
    hash: String,
    user: String,
    login: String,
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
            login: row.login,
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

#[cfg(test)]
mod tests {
    use super::super::{COMPONENT, MIGRATIONS, connect, migrate};
    use super::*;
    use crate::auth::{RegistryKind, TokenSecret};
    use crate::site::{authenticate, issue_token};
    use jiff::ToSpan;

    const MODS: RegistryKind = RegistryKind::Rmod;

    async fn store() -> SurrealSiteStore {
        let db = connect("mem://", "test", "test", None).await.unwrap();
        migrate(&db, COMPONENT, MIGRATIONS).await.unwrap();
        SurrealSiteStore::new(db)
    }

    /// A timestamp with microsecond precision, which survives a round trip unchanged.
    fn now() -> Timestamp {
        Timestamp::from_microsecond(Timestamp::now().as_microsecond()).unwrap()
    }

    #[tokio::test]
    async fn sessions_and_tickets() {
        crate::site::exercise(&store().await).await;
    }

    #[tokio::test]
    async fn tokens_authenticate_until_revoked_or_expired() {
        let store = store().await;
        let now = now();
        let user = UserId("alice's id".into());

        let grant = Grant {
            registry: RegistryKind::Rpak,
            permissions: [Permission::PublishUpdate, Permission::Yank].into(),
            packages: Some(["ui".to_owned()].into()),
        };
        let (token, secret) = issue_token(&store, &user, "laptop".into(), grant, now, None)
            .await
            .unwrap();
        assert_eq!(
            authenticate(&store, MODS, &secret, now).await.unwrap(),
            None
        );
        let found = authenticate(&store, RegistryKind::Rpak, &secret, now).await;
        assert_eq!(found.unwrap().unwrap(), token);
        assert_eq!(
            store.tokens(&user).await.unwrap()[0].last_used_at,
            Some(now)
        );

        let other = UserId("bob's id".into());
        assert!(!store.revoke_token(&other, &token.id).await.unwrap());
        assert!(store.revoke_token(&user, &token.id).await.unwrap());
        assert_eq!(
            authenticate(&store, MODS, &secret, now).await.unwrap(),
            None
        );
        assert!(store.tokens(&user).await.unwrap().is_empty());

        let expires_at = now + 1.hour();
        let (_, secret) = issue_token(
            &store,
            &user,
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
    }
}
