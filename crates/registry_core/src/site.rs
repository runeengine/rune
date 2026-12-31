//! What a site keeps for itself: the API tokens made on it, and the browsers signed in to it.
//!
//! It refers to accounts by their [`UserId`] only, since they may be kept elsewhere (see
//! [`AccountDirectory`](crate::AccountDirectory)).

use crate::StoreError;
use crate::accounts::UserId;
use crate::auth::{Grant, RegistryKind, TokenHash, TokenSecret};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::sync::Mutex;

/// Identifier of an API token, assigned by the store.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TokenId(pub String);

/// An API token, without its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiToken {
    pub id: TokenId,
    pub user: UserId,
    /// Label chosen by the user, such as the machine or CI job using it.
    pub name: String,
    pub hash: TokenHash,
    pub grant: Grant,
    pub created_at: Timestamp,
    pub expires_at: Option<Timestamp>,
    pub last_used_at: Option<Timestamp>,
}

/// A signed-in browser session, found by the hash of its cookie.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub hash: TokenHash,
    pub user: UserId,
    /// The user's login, to show it without asking who keeps the accounts.
    pub login: String,
    pub created_at: Timestamp,
    pub expires_at: Timestamp,
    /// The provider's own session to end when signing out, if it has one.
    pub provider_session: Option<ProviderSession>,
}

/// A session kept by an identity provider besides the registry's, which would sign the
/// browser straight back in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderSession {
    /// Name of the provider in this registry's URLs, such as `workos`.
    pub provider: String,
    /// The provider's identifier of the session.
    pub id: String,
}

/// A short-lived record used once, such as a sign-in in progress, found by the hash of a
/// secret handed to the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub hash: TokenHash,
    /// What the ticket is for, so that one kind cannot be used as another.
    pub kind: String,
    /// Data of the ticket, serialized by its user.
    pub payload: String,
    pub expires_at: Timestamp,
}

/// A token to store, before the store assigns its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewToken {
    pub user: UserId,
    pub name: String,
    pub hash: TokenHash,
    pub grant: Grant,
    pub created_at: Timestamp,
    pub expires_at: Option<Timestamp>,
}

/// Persistence of the tokens and sessions of a site.
///
/// Whether the accounts they are of exist is not checked. Methods return `Send` futures so that
/// they can be awaited from web handlers.
pub trait SiteStore: Send + Sync {
    fn insert_token(
        &self,
        token: NewToken,
    ) -> impl Future<Output = Result<ApiToken, StoreError>> + Send;

    fn token_by_hash(
        &self,
        hash: &TokenHash,
    ) -> impl Future<Output = Result<Option<ApiToken>, StoreError>> + Send;

    /// Tokens of `user`, oldest first.
    fn tokens(
        &self,
        user: &UserId,
    ) -> impl Future<Output = Result<Vec<ApiToken>, StoreError>> + Send;

    /// Deletes the token `id` of `user`. Returns whether it existed.
    fn revoke_token(
        &self,
        user: &UserId,
        id: &TokenId,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    fn mark_token_used(
        &self,
        id: &TokenId,
        at: Timestamp,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    fn insert_session(
        &self,
        session: Session,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// The session with `hash`, unless it has expired at `now`.
    fn session(
        &self,
        hash: &TokenHash,
        now: Timestamp,
    ) -> impl Future<Output = Result<Option<Session>, StoreError>> + Send;

    fn delete_session(
        &self,
        hash: &TokenHash,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    fn insert_ticket(&self, ticket: Ticket) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// The ticket of `kind` with `hash`, unless it has expired at `now`. It is kept.
    fn ticket(
        &self,
        hash: &TokenHash,
        kind: &str,
        now: Timestamp,
    ) -> impl Future<Output = Result<Option<Ticket>, StoreError>> + Send;

    /// Like [`ticket`](Self::ticket), but deletes it, so that it is used once. Expired
    /// tickets are deleted too.
    fn take_ticket(
        &self,
        hash: &TokenHash,
        kind: &str,
        now: Timestamp,
    ) -> impl Future<Output = Result<Option<Ticket>, StoreError>> + Send;
}

/// Creates a token for `user`. The secret is returned only here: show it to the user once.
pub async fn issue_token<S: SiteStore>(
    store: &S,
    user: &UserId,
    name: String,
    grant: Grant,
    now: Timestamp,
    expires_at: Option<Timestamp>,
) -> Result<(ApiToken, TokenSecret), StoreError> {
    let secret = TokenSecret::generate(grant.registry);
    let token = store
        .insert_token(NewToken {
            user: user.clone(),
            name,
            hash: secret.hash(),
            grant,
            created_at: now,
            expires_at,
        })
        .await?;
    Ok((token, secret))
}

/// Finds the token for `secret`, as sent by a client to `registry`, and records its use.
///
/// Returns `None` for unknown and expired tokens, and for those of another registry.
pub async fn authenticate<S: SiteStore>(
    store: &S,
    registry: RegistryKind,
    secret: &TokenSecret,
    now: Timestamp,
) -> Result<Option<ApiToken>, StoreError> {
    if secret.registry() != registry {
        return Ok(None);
    }
    let Some(token) = store.token_by_hash(&secret.hash()).await? else {
        return Ok(None);
    };
    if token.grant.registry != registry {
        return Ok(None);
    }
    if token.expires_at.is_some_and(|expires_at| expires_at <= now) {
        return Ok(None);
    }
    store.mark_token_used(&token.id, now).await?;
    Ok(Some(token))
}

/// [`SiteStore`] in memory, for tests and trying out a registry.
#[derive(Debug, Default)]
pub struct MemorySiteStore {
    state: Mutex<MemoryState>,
}

#[derive(Debug, Default)]
struct MemoryState {
    tokens: Vec<ApiToken>,
    sessions: Vec<Session>,
    tickets: Vec<Ticket>,
    next_token: u64,
}

impl MemorySiteStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, MemoryState> {
        // A panic while holding the lock cannot leave the state half-updated: every
        // method finishes its checks before changing anything.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl SiteStore for MemorySiteStore {
    async fn insert_token(&self, token: NewToken) -> Result<ApiToken, StoreError> {
        let mut state = self.state();
        if state.tokens.iter().any(|t| t.hash == token.hash) {
            return Err(StoreError::Conflict("token already exists".into()));
        }
        state.next_token += 1;
        let token = ApiToken {
            id: TokenId(format!("token-{}", state.next_token)),
            user: token.user,
            name: token.name,
            hash: token.hash,
            grant: token.grant,
            created_at: token.created_at,
            expires_at: token.expires_at,
            last_used_at: None,
        };
        state.tokens.push(token.clone());
        Ok(token)
    }

    async fn token_by_hash(&self, hash: &TokenHash) -> Result<Option<ApiToken>, StoreError> {
        Ok(self
            .state()
            .tokens
            .iter()
            .find(|t| t.hash == *hash)
            .cloned())
    }

    async fn tokens(&self, user: &UserId) -> Result<Vec<ApiToken>, StoreError> {
        Ok(self
            .state()
            .tokens
            .iter()
            .filter(|t| t.user == *user)
            .cloned()
            .collect())
    }

    async fn revoke_token(&self, user: &UserId, id: &TokenId) -> Result<bool, StoreError> {
        let mut state = self.state();
        let before = state.tokens.len();
        state.tokens.retain(|t| !(t.user == *user && t.id == *id));
        Ok(state.tokens.len() < before)
    }

    async fn mark_token_used(&self, id: &TokenId, at: Timestamp) -> Result<(), StoreError> {
        if let Some(token) = self.state().tokens.iter_mut().find(|t| t.id == *id) {
            token.last_used_at = Some(at);
        }
        Ok(())
    }

    async fn insert_session(&self, session: Session) -> Result<(), StoreError> {
        let mut state = self.state();
        if state.sessions.iter().any(|s| s.hash == session.hash) {
            return Err(StoreError::Conflict("session already exists".into()));
        }
        state.sessions.push(session);
        Ok(())
    }

    async fn session(
        &self,
        hash: &TokenHash,
        now: Timestamp,
    ) -> Result<Option<Session>, StoreError> {
        Ok(self
            .state()
            .sessions
            .iter()
            .find(|s| s.hash == *hash && s.expires_at > now)
            .cloned())
    }

    async fn delete_session(&self, hash: &TokenHash) -> Result<(), StoreError> {
        self.state().sessions.retain(|s| s.hash != *hash);
        Ok(())
    }

    async fn insert_ticket(&self, ticket: Ticket) -> Result<(), StoreError> {
        let mut state = self.state();
        if state.tickets.iter().any(|t| t.hash == ticket.hash) {
            return Err(StoreError::Conflict("ticket already exists".into()));
        }
        state.tickets.push(ticket);
        Ok(())
    }

    async fn ticket(
        &self,
        hash: &TokenHash,
        kind: &str,
        now: Timestamp,
    ) -> Result<Option<Ticket>, StoreError> {
        Ok(self
            .state()
            .tickets
            .iter()
            .find(|t| t.hash == *hash && t.kind == kind && t.expires_at > now)
            .cloned())
    }

    async fn take_ticket(
        &self,
        hash: &TokenHash,
        kind: &str,
        now: Timestamp,
    ) -> Result<Option<Ticket>, StoreError> {
        let mut state = self.state();
        let found = state
            .tickets
            .iter()
            .position(|t| t.hash == *hash && t.kind == kind)
            .map(|index| state.tickets.remove(index));
        state.tickets.retain(|t| t.expires_at > now);
        Ok(found.filter(|t| t.expires_at > now))
    }
}

/// Checks how every [`SiteStore`] must keep sessions and tickets.
#[cfg(test)]
pub(crate) async fn exercise<S: SiteStore>(store: &S) {
    use jiff::ToSpan;

    // Microsecond precision survives a round trip through every store.
    let now = Timestamp::from_microsecond(Timestamp::now().as_microsecond()).unwrap();

    // Sessions last until they expire or are deleted.
    let session = Session {
        hash: TokenHash::of("session"),
        user: UserId("alice's id".into()),
        login: "alice".into(),
        created_at: now,
        expires_at: now + 1.hour(),
        provider_session: Some(ProviderSession {
            provider: "workos".into(),
            id: "session_1".into(),
        }),
    };
    store.insert_session(session.clone()).await.unwrap();
    let without_provider = Session {
        hash: TokenHash::of("session without a provider's"),
        provider_session: None,
        ..session.clone()
    };
    store
        .insert_session(without_provider.clone())
        .await
        .unwrap();
    assert_eq!(
        store.session(&without_provider.hash, now).await.unwrap(),
        Some(without_provider)
    );
    assert_eq!(
        store.session(&session.hash, now).await.unwrap(),
        Some(session.clone())
    );
    assert_eq!(
        store.session(&session.hash, now + 2.hours()).await.unwrap(),
        None
    );
    store.delete_session(&session.hash).await.unwrap();
    assert_eq!(store.session(&session.hash, now).await.unwrap(), None);

    // Tickets are found by kind, until taken or expired.
    let ticket = Ticket {
        hash: TokenHash::of("ticket"),
        kind: "signin".into(),
        payload: "{\"a\":1}".into(),
        expires_at: now + 10.minutes(),
    };
    store.insert_ticket(ticket.clone()).await.unwrap();
    let expired = Ticket {
        hash: TokenHash::of("expired"),
        expires_at: now,
        ..ticket.clone()
    };
    store.insert_ticket(expired.clone()).await.unwrap();
    assert_eq!(
        store.ticket(&ticket.hash, "signup", now).await.unwrap(),
        None
    );
    assert_eq!(
        store.ticket(&ticket.hash, "signin", now).await.unwrap(),
        Some(ticket.clone())
    );
    assert_eq!(
        store.ticket(&expired.hash, "signin", now).await.unwrap(),
        None
    );
    assert_eq!(
        store
            .take_ticket(&ticket.hash, "signin", now)
            .await
            .unwrap(),
        Some(ticket.clone())
    );
    assert_eq!(
        store
            .take_ticket(&ticket.hash, "signin", now)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .take_ticket(&expired.hash, "signin", now)
            .await
            .unwrap(),
        None
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Permission;
    use jiff::ToSpan;

    const MODS: RegistryKind = RegistryKind::Rmod;

    #[tokio::test]
    async fn sessions_and_tickets() {
        exercise(&MemorySiteStore::new()).await;
    }

    #[tokio::test]
    async fn tokens_authenticate_until_revoked_or_expired() {
        let store = MemorySiteStore::new();
        let now = Timestamp::now();
        let user = UserId("alice's id".into());

        let (token, secret) =
            issue_token(&store, &user, "laptop".into(), Grant::full(MODS), now, None)
                .await
                .unwrap();
        let found = authenticate(&store, MODS, &secret, now)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.user, user);
        assert!(found.grant.allows(Permission::Yank, "ui"));
        let listed = store.tokens(&user).await.unwrap();
        assert_eq!(listed[0].last_used_at, Some(now));

        assert!(store.revoke_token(&user, &token.id).await.unwrap());
        assert_eq!(
            authenticate(&store, MODS, &secret, now).await.unwrap(),
            None
        );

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

        // Accounts may be shared by registries, but tokens are for one.
        let grant = Grant::full(RegistryKind::Rpak);
        let (token, secret) = issue_token(&store, &user, "rpaks".into(), grant, now, None)
            .await
            .unwrap();
        assert_eq!(
            authenticate(&store, MODS, &secret, now).await.unwrap(),
            None
        );
        let found = authenticate(&store, RegistryKind::Rpak, &secret, now).await;
        assert_eq!(found.unwrap().unwrap().id, token.id);

        let unknown = TokenSecret::generate(MODS);
        assert_eq!(
            authenticate(&store, MODS, &unknown, now).await.unwrap(),
            None
        );
    }
}
