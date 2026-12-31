//! Accounts and scopes: what a registry asks about them, and the store that keeps them.
//!
//! A registry does not manage passwords: people sign in with an identity provider (WorkOS,
//! GitHub, or any OpenID Connect provider), and an account is tied to that provider's
//! subject. Each registry keeps its own accounts, so registries can be hosted independently;
//! registries that use the same provider still recognize the same person, because the
//! provider part of an [`Identity`] names the provider itself, not a name chosen in each
//! registry's configuration.
//!
//! API tokens and browser sessions are apart, in a [`SiteStore`](crate::SiteStore).

use crate::StoreError;
use crate::scopes::{Scope, ScopeAccess, ScopeId, ScopeMember, ScopeRole};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;

/// Identifier of an account, assigned by the store.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct UserId(pub String);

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
    /// Name shown publicly and used to add members to scopes; unique within the registry.
    pub login: String,
    pub created_at: Timestamp,
}

/// What a registry asks about accounts and scopes, without being able to change them.
///
/// They may be kept by another server, so there are few questions, and each is asked once for all
/// it is about. Methods return `Send` futures so that they can be awaited from web handlers.
pub trait AccountDirectory: Send + Sync {
    /// The logins of the accounts `ids`, leaving out those that do not exist.
    fn logins(
        &self,
        ids: &[UserId],
    ) -> impl Future<Output = Result<HashMap<UserId, String>, StoreError>> + Send;

    /// The scope `name`, without its `@`.
    fn scope(&self, name: &str) -> impl Future<Output = Result<Option<Scope>, StoreError>> + Send;

    /// What `user` may do in the scope `name`, if there is such a scope.
    fn scope_access(
        &self,
        name: &str,
        user: &UserId,
    ) -> impl Future<Output = Result<Option<ScopeAccess>, StoreError>> + Send;
}

/// Persistence of accounts and scopes. Only the server that keeps them has it.
pub trait AccountStore: AccountDirectory {
    /// Identifier of this registry, made once when its database is created. It tells apart
    /// the accounts made on different registries (see [`Identity::local_provider`]).
    fn instance_id(&self) -> impl Future<Output = Result<String, StoreError>> + Send;

    /// Finds the account of `identity`, creating it with `login` if there is none. An
    /// existing account keeps its login: logins are chosen in the registry, not taken from
    /// the provider.
    ///
    /// Fails with [`StoreError::Conflict`] if a new account's `login` is taken by another or by
    /// a scope. Whether it is reserved is for the caller to check.
    fn sign_in(
        &self,
        identity: Identity,
        login: String,
        now: Timestamp,
    ) -> impl Future<Output = Result<User, StoreError>> + Send;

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

    /// Creates the scope `name` with `creator` as its admin.
    ///
    /// Fails with [`StoreError::Conflict`] if there is one, or if `name` is the login of an
    /// account other than `creator`. Whether it is reserved is for the caller to check.
    fn create_scope(
        &self,
        name: &str,
        creator: &UserId,
        now: Timestamp,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// The scopes that `user` is in, by name.
    fn scopes_of(
        &self,
        user: &UserId,
    ) -> impl Future<Output = Result<Vec<(String, ScopeRole)>, StoreError>> + Send;

    /// Adds `users` to the scope `name` with `role`. Those who are in it already become admins
    /// if that is the `role`, and keep theirs otherwise. Returns whether the scope exists.
    fn add_scope_members(
        &self,
        name: &str,
        users: &[UserId],
        role: ScopeRole,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Removes `users` from the scope `name`, ignoring those who are not in it. Changes
    /// nothing and returns `false` if no admin would be left, or the scope does not exist.
    ///
    /// The check and the change are one step, so that admins removing each other at the same
    /// time cannot leave none.
    fn remove_scope_members(
        &self,
        name: &str,
        users: &[UserId],
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;
}

pub(crate) fn scope_exists(name: &str) -> StoreError {
    StoreError::Conflict(format!("the scope `@{name}` exists already"))
}

pub(crate) fn scope_is_login(name: &str) -> StoreError {
    StoreError::Conflict(format!(
        "`@{name}` cannot be made: `{name}` is the login of someone else"
    ))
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
    scopes: Vec<Scope>,
    next_user: u64,
}

impl MemoryState {
    fn login(&self, id: &UserId) -> Option<String> {
        let user = self.users.iter().find(|u| u.id == *id)?;
        Some(user.login.clone())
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

impl AccountDirectory for MemoryAccountStore {
    async fn logins(&self, ids: &[UserId]) -> Result<HashMap<UserId, String>, StoreError> {
        let state = self.state();
        let login = |id: &UserId| Some((id.clone(), state.login(id)?));
        Ok(ids.iter().filter_map(login).collect())
    }

    async fn scope(&self, name: &str) -> Result<Option<Scope>, StoreError> {
        let state = self.state();
        let mut scope = state.scopes.iter().find(|s| s.name == name).cloned();
        for member in scope.iter_mut().flat_map(|scope| &mut scope.members) {
            member.login = state.login(&member.user);
        }
        Ok(scope)
    }

    async fn scope_access(
        &self,
        name: &str,
        user: &UserId,
    ) -> Result<Option<ScopeAccess>, StoreError> {
        let state = self.state();
        let scope = state.scopes.iter().find(|s| s.name == name);
        Ok(scope.map(|scope| ScopeAccess {
            scope: scope.id.clone(),
            login: state.login(user),
            role: scope.role(user),
        }))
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
        if state.scopes.iter().any(|s| s.name == login) {
            return Err(StoreError::Conflict(format!(
                "login `{login}` is taken by the scope `@{login}`"
            )));
        }
        state.next_user += 1;
        let user = User {
            id: UserId(format!("user-{}", state.next_user)),
            identity,
            login,
            created_at: now,
        };
        state.users.push(user.clone());
        Ok(user)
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

    async fn create_scope(
        &self,
        name: &str,
        creator: &UserId,
        _now: Timestamp,
    ) -> Result<(), StoreError> {
        let mut state = self.state();
        if state.scopes.iter().any(|s| s.name == name) {
            return Err(scope_exists(name));
        }
        if state
            .users
            .iter()
            .any(|u| u.login == name && u.id != *creator)
        {
            return Err(scope_is_login(name));
        }
        state.scopes.push(Scope {
            id: ScopeId(crate::auth::random_secret()),
            name: name.to_owned(),
            members: vec![ScopeMember {
                user: creator.clone(),
                login: None, // Looked up when asked for.
                role: ScopeRole::Admin,
            }],
        });
        Ok(())
    }

    async fn scopes_of(&self, user: &UserId) -> Result<Vec<(String, ScopeRole)>, StoreError> {
        let state = self.state();
        let scopes = state.scopes.iter();
        let mut scopes: Vec<_> = scopes
            .filter_map(|scope| Some((scope.name.clone(), scope.role(user)?)))
            .collect();
        scopes.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(scopes)
    }

    async fn add_scope_members(
        &self,
        name: &str,
        users: &[UserId],
        role: ScopeRole,
    ) -> Result<bool, StoreError> {
        let mut state = self.state();
        let Some(scope) = state.scopes.iter_mut().find(|s| s.name == name) else {
            return Ok(false);
        };
        for user in users {
            match scope.members.iter_mut().find(|m| m.user == *user) {
                Some(member) if role == ScopeRole::Admin => member.role = role,
                Some(_) => {}
                None => scope.members.push(ScopeMember {
                    user: user.clone(),
                    login: None,
                    role,
                }),
            }
        }
        Ok(true)
    }

    async fn remove_scope_members(&self, name: &str, users: &[UserId]) -> Result<bool, StoreError> {
        let mut state = self.state();
        let Some(scope) = state.scopes.iter_mut().find(|s| s.name == name) else {
            return Ok(false);
        };
        let stays = |m: &ScopeMember| !users.contains(&m.user);
        if !scope
            .members
            .iter()
            .any(|m| m.role == ScopeRole::Admin && stays(m))
        {
            return Ok(false);
        }
        scope.members.retain(stays);
        Ok(true)
    }
}

/// Checks the behavior every [`AccountStore`] must have, apart from scopes.
#[cfg(test)]
pub(crate) async fn exercise<S: AccountStore>(store: &S) {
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
    assert_eq!(store.users().await.unwrap(), [aaron.clone(), alice.clone()]);

    // Those who do not exist are left out.
    let missing = UserId("missing".into());
    let asked = [
        alice.id.clone(),
        missing,
        aaron.id.clone(),
        alice.id.clone(),
    ];
    let logins = [(alice.id, alice.login), (aaron.id, aaron.login)];
    assert_eq!(store.logins(&asked).await.unwrap(), HashMap::from(logins));
    assert!(store.logins(&[]).await.unwrap().is_empty());
}

/// Checks how every [`AccountStore`] must keep scopes.
#[cfg(test)]
pub(crate) async fn exercise_scopes<S: AccountStore>(store: &S) {
    let now = Timestamp::now();
    let sign_in = async |login: &str| {
        let identity = Identity {
            provider: "github".into(),
            subject: format!("id of {login}"),
        };
        let user = store.sign_in(identity, login.into(), now).await?;
        Ok::<_, StoreError>(user.id)
    };
    let conflict = |result: Result<(), StoreError>, says: &str| {
        let error = result.unwrap_err();
        assert!(matches!(error, StoreError::Conflict(_)), "{error}");
        assert!(error.to_string().contains(says), "{error}");
    };
    let member = |user: &UserId, login: &str, role| ScopeMember {
        user: user.clone(),
        login: Some(login.into()),
        role,
    };
    use ScopeRole::{Admin, Member};
    let members = async |name: &str| store.scope(name).await.unwrap().unwrap().members;

    let alice = sign_in("alice").await.unwrap();
    let bob = sign_in("bob").await.unwrap();
    let carol = sign_in("carol").await.unwrap();

    // Scopes are named like nothing else, but for the login of who makes them.
    assert_eq!(store.scope("alice").await.unwrap(), None);
    store.create_scope("alice", &alice, now).await.unwrap();
    let scope = store.scope("alice").await.unwrap().unwrap();
    assert_eq!(scope.name, "alice");
    assert_eq!(scope.members, [member(&alice, "alice", Admin)]);
    assert_eq!(scope.role(&alice), Some(Admin));
    assert_eq!(scope.role(&bob), None);
    assert!(!scope.id.0.is_empty());
    let access = async |name: &str, user: &UserId| store.scope_access(name, user).await.unwrap();
    let granted_in = |scope: &ScopeId, login: Option<&str>, role| {
        let (scope, login) = (scope.clone(), login.map(Into::into));
        Some(ScopeAccess { scope, login, role })
    };
    let granted = |login, role| granted_in(&scope.id, login, role);
    let missing = UserId("missing".into());
    assert_eq!(
        access("alice", &alice).await,
        granted(Some("alice"), Some(Admin))
    );
    assert_eq!(access("alice", &bob).await, granted(Some("bob"), None));
    assert_eq!(access("alice", &missing).await, granted(None, None));
    assert_eq!(access("other", &alice).await, None);
    store.create_scope("acme", &alice, now).await.unwrap();
    let acme = store.scope("acme").await.unwrap().unwrap().id;
    assert_ne!(acme, scope.id);
    for creator in [&alice, &bob] {
        conflict(store.create_scope("acme", creator, now).await, "exists");
        conflict(store.create_scope("alice", creator, now).await, "exists");
    }
    conflict(store.create_scope("bob", &alice, now).await, "someone else");
    assert_eq!(store.scope("bob").await.unwrap(), None);
    conflict(sign_in("acme").await.map(drop), "scope");
    // Nothing is left of what failed.
    store.create_scope("bob", &bob, now).await.unwrap();

    // Adding again changes nothing, but for making a member an admin.
    let added = [bob.clone(), alice.clone(), bob.clone()];
    assert!(
        store
            .add_scope_members("acme", &added, Member)
            .await
            .unwrap()
    );
    assert_eq!(
        members("acme").await,
        [member(&alice, "alice", Admin), member(&bob, "bob", Member)]
    );
    assert_eq!(
        access("acme", &bob).await,
        granted_in(&acme, Some("bob"), Some(Member))
    );
    assert_eq!(members("alice").await, [member(&alice, "alice", Admin)]);
    let scopes_of = async |user: &UserId| store.scopes_of(user).await.unwrap();
    let named = |name: &str, role| (name.to_owned(), role);
    assert_eq!(
        scopes_of(&alice).await,
        [named("acme", Admin), named("alice", Admin)]
    );
    assert_eq!(
        scopes_of(&bob).await,
        [named("acme", Member), named("bob", Admin)]
    );
    assert!(scopes_of(&carol).await.is_empty());

    // The last admin stays, whoever else is a member.
    let only_alice = std::slice::from_ref(&alice);
    assert!(
        !store
            .remove_scope_members("acme", only_alice)
            .await
            .unwrap()
    );
    assert!(!store.remove_scope_members("acme", &added).await.unwrap());
    assert_eq!(members("acme").await.len(), 2);
    let new_admins = [bob.clone(), carol.clone()];
    assert!(
        store
            .add_scope_members("acme", &new_admins, Admin)
            .await
            .unwrap()
    );
    assert!(store.remove_scope_members("acme", &added).await.unwrap());
    assert_eq!(members("acme").await, [member(&carol, "carol", Admin)]);
    // It is the same scope, whoever is in it.
    assert_eq!(store.scope("acme").await.unwrap().unwrap().id, acme);
    // Those who are not in it are ignored.
    assert!(store.remove_scope_members("acme", &added).await.unwrap());

    assert!(
        !store
            .add_scope_members("other", &added, Member)
            .await
            .unwrap()
    );
    assert!(!store.remove_scope_members("other", &added).await.unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn accounts() {
        exercise(&MemoryAccountStore::new()).await;
    }

    #[tokio::test]
    async fn scopes() {
        exercise_scopes(&MemoryAccountStore::new()).await;
    }
}
