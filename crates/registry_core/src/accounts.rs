//! Registry accounts and their API tokens, and the store that keeps them.
//!
//! A registry does not manage passwords: people sign in with an identity provider (WorkOS,
//! GitHub, or any OpenID Connect provider), and an account is tied to that provider's
//! subject. Each registry keeps its own accounts, so registries can be hosted independently;
//! registries that use the same provider still recognize the same person, because the
//! provider part of an [`Identity`] names the provider itself, not a name chosen in each
//! registry's configuration.
//!
//! Browser sign-in also keeps [`Session`]s and short-lived [`Ticket`]s here.

use crate::StoreError;
use crate::auth::{Grant, TokenHash, TokenSecret};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::sync::Mutex;

/// Identifier of an account, assigned by the store.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UserId(pub String);

/// Identifier of an API token, assigned by the store.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TokenId(pub String);

/// Who a person is at an identity provider.
///
/// `provider` identifies the provider itself, the same in every registry that uses it, so
/// that the rmod and rpak registries (or any others) recognize the same person:
///
/// | Provider | `provider` | `subject` |
/// |---|---|---|
/// | GitHub (github.com) | `github` | the numeric user id |
/// | OpenID Connect | the issuer URL, without a trailing `/` | the ID token's `sub` |
/// | WorkOS | `workos:<client id of the environment's default application>` | the user id (`user_01…`) |
/// | Accounts made on the server (`token create`) | `local:<registry instance id>` | the login |
///
/// A subject is only unique within its provider, which is why both are needed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Identity {
    pub provider: String,
    /// The provider's stable identifier for the person (not their login, which may change).
    pub subject: String,
}

impl Identity {
    /// The `provider` of accounts made on the registry `instance` itself, which no other
    /// registry shares.
    pub fn local_provider(instance: &str) -> String {
        format!("local:{instance}")
    }
}

/// A registry account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: UserId,
    pub identity: Identity,
    /// Name shown publicly and used to add owners; unique within the registry.
    pub login: String,
    pub created_at: Timestamp,
}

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

/// Persistence of accounts and tokens.
///
/// Methods return `Send` futures so that they can be awaited from web handlers.
pub trait AccountStore: Send + Sync {
    /// Identifier of this registry, made once when its database is created. It tells apart
    /// the accounts made on different registries (see [`Identity::local_provider`]).
    fn instance_id(&self) -> impl Future<Output = Result<String, StoreError>> + Send;

    /// Finds the account of `identity`, creating it with `login` if there is none. An
    /// existing account keeps its login: logins are chosen in the registry, not taken from
    /// the provider.
    ///
    /// Fails with [`StoreError::Conflict`] if a new account's `login` is taken.
    fn sign_in(
        &self,
        identity: Identity,
        login: String,
        now: Timestamp,
    ) -> impl Future<Output = Result<User, StoreError>> + Send;

    fn user(&self, id: &UserId) -> impl Future<Output = Result<Option<User>, StoreError>> + Send;

    fn user_by_identity(
        &self,
        identity: &Identity,
    ) -> impl Future<Output = Result<Option<User>, StoreError>> + Send;

    fn user_by_login(
        &self,
        login: &str,
    ) -> impl Future<Output = Result<Option<User>, StoreError>> + Send;

    /// Every account, by login.
    fn users(&self) -> impl Future<Output = Result<Vec<User>, StoreError>> + Send;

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
pub async fn issue_token<S: AccountStore>(
    store: &S,
    user: &UserId,
    name: String,
    grant: Grant,
    now: Timestamp,
    expires_at: Option<Timestamp>,
) -> Result<(ApiToken, TokenSecret), StoreError> {
    let secret = TokenSecret::generate();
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

/// Finds the account and token for `secret`, as sent by a client, and records its use.
///
/// Returns `None` for unknown and expired tokens.
pub async fn authenticate<S: AccountStore>(
    store: &S,
    secret: &TokenSecret,
    now: Timestamp,
) -> Result<Option<(User, ApiToken)>, StoreError> {
    let Some(token) = store.token_by_hash(&secret.hash()).await? else {
        return Ok(None);
    };
    if token.expires_at.is_some_and(|expires_at| expires_at <= now) {
        return Ok(None);
    }
    let Some(user) = store.user(&token.user).await? else {
        return Ok(None);
    };
    store.mark_token_used(&token.id, now).await?;
    Ok(Some((user, token)))
}

/// [`AccountStore`] in memory, for tests and trying out a registry.
#[derive(Debug, Default)]
pub struct MemoryAccountStore {
    state: Mutex<MemoryState>,
}

#[derive(Debug, Default)]
struct MemoryState {
    instance_id: Option<String>,
    users: Vec<User>,
    tokens: Vec<ApiToken>,
    sessions: Vec<Session>,
    tickets: Vec<Ticket>,
    next_id: u64,
}

impl MemoryState {
    fn next_id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}{}", self.next_id)
    }
}

impl MemoryAccountStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> std::sync::MutexGuard<'_, MemoryState> {
        // A panic while holding the lock cannot leave the state half-updated: every
        // method finishes its checks before changing anything.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl AccountStore for MemoryAccountStore {
    async fn instance_id(&self) -> Result<String, StoreError> {
        Ok(self
            .state()
            .instance_id
            .get_or_insert_with(crate::auth::random_secret)
            .clone())
    }

    async fn sign_in(
        &self,
        identity: Identity,
        login: String,
        now: Timestamp,
    ) -> Result<User, StoreError> {
        let mut state = self.state();
        if let Some(user) = state.users.iter().find(|u| u.identity == identity) {
            return Ok(user.clone());
        }
        if state.users.iter().any(|u| u.login == login) {
            return Err(StoreError::Conflict(format!("login `{login}` is taken")));
        }
        let user = User {
            id: UserId(state.next_id("user-")),
            identity,
            login,
            created_at: now,
        };
        state.users.push(user.clone());
        Ok(user)
    }

    async fn user(&self, id: &UserId) -> Result<Option<User>, StoreError> {
        Ok(self.state().users.iter().find(|u| u.id == *id).cloned())
    }

    async fn user_by_identity(&self, identity: &Identity) -> Result<Option<User>, StoreError> {
        Ok(self
            .state()
            .users
            .iter()
            .find(|u| u.identity == *identity)
            .cloned())
    }

    async fn user_by_login(&self, login: &str) -> Result<Option<User>, StoreError> {
        Ok(self
            .state()
            .users
            .iter()
            .find(|u| u.login == login)
            .cloned())
    }

    async fn users(&self) -> Result<Vec<User>, StoreError> {
        let mut users = self.state().users.clone();
        users.sort_by(|a, b| a.login.cmp(&b.login));
        Ok(users)
    }

    async fn insert_token(&self, token: NewToken) -> Result<ApiToken, StoreError> {
        let mut state = self.state();
        if !state.users.iter().any(|u| u.id == token.user) {
            return Err(StoreError::Conflict(format!(
                "no user with id `{}`",
                token.user.0
            )));
        }
        if state.tokens.iter().any(|t| t.hash == token.hash) {
            return Err(StoreError::Conflict("token already exists".into()));
        }
        let token = ApiToken {
            id: TokenId(state.next_id("token-")),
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

/// Checks the behavior every [`AccountStore`] must have, apart from tokens.
#[cfg(test)]
pub(crate) async fn exercise<S: AccountStore>(store: &S) {
    use jiff::ToSpan;

    // Microsecond precision survives a round trip through every store.
    let now = Timestamp::from_microsecond(Timestamp::now().as_microsecond()).unwrap();
    let github = |subject: &str| Identity {
        provider: "github".into(),
        subject: subject.into(),
    };

    let instance = store.instance_id().await.unwrap();
    assert!(!instance.is_empty());
    assert_eq!(store.instance_id().await.unwrap(), instance);

    // Signing in again finds the account and keeps its login.
    let alice = store
        .sign_in(github("1"), "alice".into(), now)
        .await
        .unwrap();
    let again = store
        .sign_in(github("1"), "other".into(), now)
        .await
        .unwrap();
    assert_eq!(again, alice);
    assert_eq!(
        store.user_by_identity(&github("1")).await.unwrap(),
        Some(alice.clone())
    );
    assert_eq!(store.user_by_identity(&github("2")).await.unwrap(), None);
    // The same subject at another provider is another person.
    let elsewhere = Identity {
        provider: "https://auth.example.com".into(),
        subject: "1".into(),
    };
    assert_eq!(store.user_by_identity(&elsewhere).await.unwrap(), None);
    let err = store
        .sign_in(elsewhere, "alice".into(), now)
        .await
        .unwrap_err();
    assert!(matches!(err, StoreError::Conflict(_)), "{err}");
    let aaron = store
        .sign_in(github("3"), "aaron".into(), now)
        .await
        .unwrap();
    assert_eq!(store.users().await.unwrap(), [aaron, alice.clone()]);

    // Sessions last until they expire or are deleted.
    let session = Session {
        hash: TokenHash::of("session"),
        user: alice.id.clone(),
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
    use crate::auth::Scope;
    use jiff::ToSpan;

    fn github(subject: &str) -> Identity {
        Identity {
            provider: "github".into(),
            subject: subject.into(),
        }
    }

    #[tokio::test]
    async fn accounts_sessions_and_tickets() {
        exercise(&MemoryAccountStore::new()).await;
    }

    #[tokio::test]
    async fn tokens_authenticate_until_revoked_or_expired() {
        let store = MemoryAccountStore::new();
        let now = Timestamp::now();
        let user = store
            .sign_in(github("1"), "alice".into(), now)
            .await
            .unwrap();

        let (token, secret) =
            issue_token(&store, &user.id, "laptop".into(), Grant::full(), now, None)
                .await
                .unwrap();
        let (found_user, found_token) = authenticate(&store, &secret, now).await.unwrap().unwrap();
        assert_eq!(found_user, user);
        assert!(found_token.grant.allows(Scope::Yank, "ui"));
        let listed = store.tokens(&user.id).await.unwrap();
        assert_eq!(listed[0].last_used_at, Some(now));

        assert!(store.revoke_token(&user.id, &token.id).await.unwrap());
        assert_eq!(authenticate(&store, &secret, now).await.unwrap(), None);

        let expires_at = now + 1.hour();
        let (_, secret) = issue_token(
            &store,
            &user.id,
            "ci".into(),
            Grant::full(),
            now,
            Some(expires_at),
        )
        .await
        .unwrap();
        assert!(authenticate(&store, &secret, now).await.unwrap().is_some());
        assert_eq!(
            authenticate(&store, &secret, expires_at).await.unwrap(),
            None
        );

        let unknown = TokenSecret::generate();
        assert_eq!(authenticate(&store, &unknown, now).await.unwrap(), None);
    }
}
