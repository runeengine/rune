//! The registry when what keeps its accounts and scopes is another server: one restored to an older
//! state, or one that cannot be reached.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use jiff::{Timestamp, ToSpan};
use registry_core::web::SESSION_COOKIE;
use registry_core::{
    AccountDirectory, AccountStore, Grant, Identity, MemoryAccountStore, MemoryBlobStore,
    MemorySiteStore, Scope, ScopeAccess, ScopeRole, Session, SiteStore, StoreError, TokenHash,
    TokenKind, TokenSecret, User, UserId, issue_token,
};
use rmod::Package;
use rmod_api::{ErrorBody, ErrorCode, ModDetails, paths};
use rmod_registry::{MemoryPackageStore, Registry, router};
use semver::Version;
use std::collections::HashMap;
use std::sync::Arc;

type TestRegistry<A> = Arc<Registry<A, MemorySiteStore, MemoryPackageStore, MemoryBlobStore>>;

/// A registry with the scope `@alice` of alice, and a token of hers.
async fn registry() -> (TestRegistry<MemoryAccountStore>, TokenSecret) {
    let registry = Arc::new(Registry::new(
        MemoryAccountStore::new(),
        MemorySiteStore::new(),
        MemoryPackageStore::new(),
        MemoryBlobStore::new(),
    ));
    let alice = sign_in(&registry.accounts, "alice").await;
    let created = registry
        .accounts
        .create_scope("alice", &alice, Timestamp::now());
    created.await.unwrap();
    let token = token(&registry.site, &alice).await;
    (registry, token)
}

/// `registry` with other `accounts`, and everything else as it was.
fn with_accounts<A>(registry: TestRegistry<MemoryAccountStore>, accounts: A) -> TestRegistry<A> {
    let registry = Arc::into_inner(registry).expect("nothing else uses the registry");
    Arc::new(Registry::new(
        accounts,
        registry.site,
        registry.packages,
        registry.blobs,
    ))
}

async fn sign_in(accounts: &MemoryAccountStore, login: &str) -> UserId {
    let identity = Identity {
        provider: "test".into(),
        subject: login.into(),
    };
    let user = accounts.sign_in(identity, login.into(), Timestamp::now());
    user.await.unwrap().id
}

async fn token(site: &MemorySiteStore, user: &UserId) -> TokenSecret {
    let grant = Grant::full(TokenKind::Rmod);
    let issued = issue_token(site, user, "test".into(), grant, Timestamp::now(), None);
    issued.await.unwrap().1
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, String) {
    let response = tower::ServiceExt::oneshot(app.clone(), request)
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

async fn get(app: &Router, path: &str) -> (StatusCode, String) {
    send(app, Request::get(path).body(Body::empty()).unwrap()).await
}

/// Sends a change with `token`. Returns the error code if it is refused.
async fn change(
    app: &Router,
    method: Method,
    path: &str,
    token: &TokenSecret,
    body: impl Into<Body>,
) -> Result<(), (StatusCode, ErrorCode)> {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", token.as_str()))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.into())
        .unwrap();
    let (status, body) = send(app, request).await;
    if status.is_success() {
        return Ok(());
    }
    let error: ErrorBody = serde_json::from_str(&body).unwrap();
    Err((status, error.code))
}

async fn publish(
    app: &Router,
    token: &TokenSecret,
    name: &str,
    version: &str,
) -> Result<(), (StatusCode, ErrorCode)> {
    let manifest =
        format!("[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"mod.wasm\"\n");
    let package = Package::new(manifest, b"code".to_vec()).unwrap();
    change(
        app,
        Method::PUT,
        &paths::mods(),
        token,
        package.to_archive(),
    )
    .await
}

#[tokio::test]
async fn mods_stay_with_the_scope_they_were_published_in() {
    let (registry, alice) = registry().await;
    let app = router(registry.clone());
    publish(&app, &alice, "@alice/physics", "1.0.0")
        .await
        .unwrap();
    drop(app);

    // The accounts are restored to before `@alice` was made, and someone else makes it.
    let accounts = MemoryAccountStore::new();
    sign_in(&accounts, "someone").await;
    let mallory = sign_in(&accounts, "mallory").await;
    let created = accounts.create_scope("alice", &mallory, Timestamp::now());
    created.await.unwrap();
    let registry = with_accounts(registry, accounts);
    let mallory = token(&registry.site, &mallory).await;
    let app = router(registry);

    let forbidden = Err((StatusCode::FORBIDDEN, ErrorCode::Forbidden));
    let published = publish(&app, &mallory, "@alice/physics", "1.0.1").await;
    assert_eq!(published, forbidden);
    let yank = paths::yank("@alice/physics", &Version::new(1, 0, 0));
    let unyank = paths::unyank("@alice/physics", &Version::new(1, 0, 0));
    for path in [yank, unyank] {
        let changed = change(&app, Method::PUT, &path, &mallory, Body::empty()).await;
        assert_eq!(changed, forbidden);
    }
    let (status, index) = get(&app, &paths::index("@alice/physics")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!index.contains("1.0.1"), "{index}");
    assert!(index.contains(r#""yanked":false"#), "{index}");

    // The scope is theirs otherwise.
    publish(&app, &mallory, "@alice/other", "1.0.0")
        .await
        .unwrap();
}

/// Accounts kept by a server that cannot be reached.
struct Unreachable;

fn unreachable<T>() -> Result<T, StoreError> {
    Err(StoreError::Unavailable("connection refused".into()))
}

impl AccountDirectory for Unreachable {
    async fn logins(&self, _: &[UserId]) -> Result<HashMap<UserId, String>, StoreError> {
        unreachable()
    }

    async fn scope(&self, _: &str) -> Result<Option<Scope>, StoreError> {
        unreachable()
    }

    async fn scope_access(&self, _: &str, _: &UserId) -> Result<Option<ScopeAccess>, StoreError> {
        unreachable()
    }
}

impl AccountStore for Unreachable {
    async fn instance_id(&self) -> Result<String, StoreError> {
        unreachable()
    }

    async fn sign_in(&self, _: Identity, _: String, _: Timestamp) -> Result<User, StoreError> {
        unreachable()
    }

    async fn user_by_identity(&self, _: &Identity) -> Result<Option<User>, StoreError> {
        unreachable()
    }

    async fn user_by_login(&self, _: &str) -> Result<Option<User>, StoreError> {
        unreachable()
    }

    async fn users(&self) -> Result<Vec<User>, StoreError> {
        unreachable()
    }

    async fn create_scope(&self, _: &str, _: &UserId, _: Timestamp) -> Result<(), StoreError> {
        unreachable()
    }

    async fn scopes_of(&self, _: &UserId) -> Result<Vec<(String, ScopeRole)>, StoreError> {
        unreachable()
    }

    async fn add_scope_members(
        &self,
        _: &str,
        _: &[UserId],
        _: ScopeRole,
    ) -> Result<bool, StoreError> {
        unreachable()
    }

    async fn remove_scope_members(&self, _: &str, _: &[UserId]) -> Result<bool, StoreError> {
        unreachable()
    }
}

/// A registry with `@alice/physics` 1.0.0, whose accounts cannot be reached since.
async fn without_accounts() -> (Router, TestRegistry<Unreachable>, TokenSecret) {
    let (registry, alice) = registry().await;
    let app = router(registry.clone());
    publish(&app, &alice, "@alice/physics", "1.0.0")
        .await
        .unwrap();
    drop(app);
    let registry = with_accounts(registry, Unreachable);
    (router(registry.clone()), registry, alice)
}

#[tokio::test]
async fn reading_works_without_the_accounts() {
    let (app, ..) = without_accounts().await;
    for path in [
        paths::index("@alice/physics"),
        paths::download("@alice/physics", &Version::new(1, 0, 0)),
        paths::mods(),
        "/".to_owned(),
        "/mods?q=physics".to_owned(),
    ] {
        let (status, body) = get(&app, &path).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
    }

    let (status, details) = get(&app, &paths::mod_details("@alice/physics")).await;
    assert_eq!(status, StatusCode::OK, "{details}");
    let details: ModDetails = serde_json::from_str(&details).unwrap();
    assert_eq!(details.versions[0].version, Version::new(1, 0, 0));
    assert_eq!(details.versions[0].published_by, None);

    let (status, html) = get(&app, "/mods/@alice/physics").await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("cannot be shown right now"), "{html}");
    assert!(!html.contains("alice</td>"), "{html}");
}

#[tokio::test]
async fn changes_wait_for_the_accounts() {
    let (app, registry, alice) = without_accounts().await;
    let unavailable = Err((StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Unavailable));
    let published = publish(&app, &alice, "@alice/physics", "1.0.1").await;
    assert_eq!(published, unavailable);
    let yank = paths::yank("@alice/physics", &Version::new(1, 0, 0));
    let yanked = change(&app, Method::PUT, &yank, &alice, Body::empty()).await;
    assert_eq!(yanked, unavailable);
    let hash = TokenHash::of(alice.as_str());
    let token = registry.site.token_by_hash(&hash).await;
    let user = token.unwrap().unwrap().user;
    let (grant, now) = (Grant::full(TokenKind::Account), Timestamp::now());
    let issued = issue_token(&registry.site, &user, "t".into(), grant, now, None).await;
    let account = issued.unwrap().1;
    let scope = paths::scope("acme");
    for method in [Method::PUT, Method::GET] {
        let answer = change(&app, method, &scope, &account, Body::empty()).await;
        assert_eq!(answer, unavailable);
    }
}

#[tokio::test]
async fn tokens_are_managed_without_the_accounts() {
    let (app, registry, alice) = without_accounts().await;
    let hash = TokenHash::of(alice.as_str());
    let token = registry.site.token_by_hash(&hash).await;
    let token = token.unwrap().unwrap();
    let now = Timestamp::now();
    let session = Session {
        hash: TokenHash::of("secret"),
        user: token.user.clone(),
        login: "alice".into(),
        created_at: now,
        expires_at: now + 1.hour(),
        provider_session: None,
    };
    registry.site.insert_session(session).await.unwrap();

    let cookie = format!("{SESSION_COOKIE}=secret");
    let page = Request::get("/account").header(header::COOKIE, &cookie);
    let (status, html) = send(&app, page.body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("<h1>alice</h1>"), "{html}");
    let (_, csrf) = html.split_once(r#"name="csrf" value=""#).unwrap();
    let (csrf, _) = csrf.split_once('"').unwrap();

    let revoke = Request::post(format!("/account/tokens/{}/revoke", token.id.0))
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(format!("csrf={csrf}")))
        .unwrap();
    let (status, html) = send(&app, revoke).await;
    assert_eq!(status, StatusCode::SEE_OTHER, "{html}");
    assert!(registry.site.tokens(&token.user).await.unwrap().is_empty());
}
