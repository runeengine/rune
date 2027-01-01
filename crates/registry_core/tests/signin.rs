//! Signing in through the web pages, with stand-in identity providers on local ports.

use axum::Json;
use axum::Router;
use axum::body::Body;
use axum::extract::Form;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use registry_core::signin::{
    GitHubProvider, IdentityProvider, OidcProvider, WorkOsProvider, pkce_challenge,
};
use registry_core::web::{SESSION_COOKIE, SignInPages, TokenPages, WebConfig, WebState, router};
use registry_core::{
    AccountDirectory, AccountStore, Grant, Identity, MemoryAccountStore, MemorySiteStore,
    Permission, ReservedNames, ScopeRole, Session, SiteStore, Ticket, TokenHash, TokenKind,
    TokenSecret, UserId, authenticate,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use tower::ServiceExt;

/// Serves `app` on a local port and returns its URL.
async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

fn jwt(claims: Value) -> String {
    let part = |v: Value| URL_SAFE_NO_PAD.encode(v.to_string());
    format!(
        "{}.{}.not-checked",
        part(json!({"alg": "RS256"})),
        part(claims)
    )
}

/// An OpenID Connect provider at a local URL. The code sent to its token endpoint is used as
/// the nonce of the ID token, or `"expired"` gives an expired token.
async fn oidc_issuer(subject: &'static str) -> String {
    let issuer = Arc::new(std::sync::OnceLock::<String>::new());
    let discovery_issuer = issuer.clone();
    let token_issuer = issuer.clone();
    let app = Router::new()
        .route(
            "/.well-known/openid-configuration",
            get(move || {
                let issuer = discovery_issuer.get().unwrap().clone();
                async move {
                    Json(json!({
                        "issuer": issuer,
                        "authorization_endpoint": format!("{issuer}/authorize"),
                        "token_endpoint": format!("{issuer}/token"),
                    }))
                }
            }),
        )
        .route(
            "/token",
            post(move |Form(form): Form<HashMap<String, String>>| {
                let issuer = token_issuer.get().unwrap().clone();
                async move {
                    assert_eq!(form["grant_type"], "authorization_code");
                    assert_eq!(form["client_secret"], "secret");
                    assert!(!form["code_verifier"].is_empty());
                    let code = &form["code"];
                    let exp = if code == "expired" {
                        1
                    } else {
                        4_000_000_000i64
                    };
                    Json(json!({
                        "access_token": "unused",
                        "id_token": jwt(json!({
                            "iss": issuer,
                            "sub": subject,
                            "aud": ["client", "other"],
                            "exp": exp,
                            "nonce": code,
                            "preferred_username": "Alice.Smith",
                            "email": "alice@example.com",
                        })),
                    }))
                }
            }),
        );
    let url = serve(app).await;
    issuer.set(url.clone()).unwrap();
    url
}

struct TestRegistry {
    accounts: MemoryAccountStore,
    site: MemorySiteStore,
    web: WebConfig,
    reserved: ReservedNames,
}

impl WebState for TestRegistry {
    type Site = MemorySiteStore;

    fn site(&self) -> &MemorySiteStore {
        &self.site
    }

    fn web(&self) -> &WebConfig {
        &self.web
    }
}

impl SignInPages for TestRegistry {
    type Accounts = MemoryAccountStore;

    fn accounts(&self) -> &MemoryAccountStore {
        &self.accounts
    }

    fn reserved_names(&self) -> &ReservedNames {
        &self.reserved
    }
}

impl TokenPages for TestRegistry {
    fn kind(&self) -> TokenKind {
        TokenKind::Rmod
    }
}

async fn send(app: &Router, request: Request<Body>) -> (Response, String) {
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = http_body_util::BodyExt::collect(body)
        .await
        .unwrap()
        .to_bytes();
    (
        Response::from_parts(parts, Body::empty()),
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

fn get_req(uri: &str, cookie: Option<&str>) -> Request<Body> {
    let mut request = Request::get(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::empty()).unwrap()
}

fn post_req(uri: &str, cookie: Option<&str>, form: &[(&str, &str)]) -> Request<Body> {
    let body: String = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish();
    let mut request =
        Request::post(uri).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.body(Body::from(body)).unwrap()
}

fn location(response: &Response) -> String {
    response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned()
}

fn query_param(url: &str, name: &str) -> String {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
        .unwrap_or_else(|| panic!("no {name} in {url}"))
}

/// The `name=value` part of the response's first cookie.
fn session_cookie(response: &Response) -> String {
    let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(set_cookie.contains("HttpOnly"), "{set_cookie}");
    set_cookie.split(';').next().unwrap().to_owned()
}

fn hidden_field(html: &str, name: &str) -> String {
    let marker = format!("name=\"{name}\" value=\"");
    let start = html
        .find(&marker)
        .unwrap_or_else(|| panic!("no {name} in {html}"))
        + marker.len();
    html[start..].split('"').next().unwrap().to_owned()
}

/// Signs in with the `oidc` provider; returns the redirect after the callback.
async fn sign_in(app: &Router, code_is_nonce: bool) -> Response {
    let (response, _) = send(app, get_req("/auth/oidc/login?return_to=/account", None)).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let authorize = location(&response);
    let state = query_param(&authorize, "state");
    let code = if code_is_nonce {
        query_param(&authorize, "nonce")
    } else {
        "wrong-nonce".to_owned()
    };
    let (response, _) = send(
        app,
        get_req(
            &format!("/auth/oidc/callback?code={code}&state={state}"),
            Some(&session_cookie(&response)),
        ),
    )
    .await;
    response
}

#[tokio::test]
async fn sign_up_sign_in_and_manage_tokens() {
    let issuer = oidc_issuer("subject-1").await;
    let provider = OidcProvider::discover("oidc", "Example SSO", &issuer, "client", "secret")
        .await
        .unwrap();
    assert_eq!(provider.provider_id(), issuer);
    let registry = Arc::new(TestRegistry {
        accounts: MemoryAccountStore::new(),
        site: MemorySiteStore::new(),
        web: WebConfig::new("http://registry.test", "test registry").with_provider(provider),
        reserved: ReservedNames::default(),
    });
    let app = router(registry.clone());

    // With one provider, the sign-in page goes straight to it.
    let (response, _) = send(&app, get_req("/login?return_to=/account", None)).await;
    assert_eq!(location(&response), "/auth/oidc/login?return_to=%2Faccount");

    // The first sign-in asks for a login, suggesting one.
    let response = sign_in(&app, true).await;
    let signup = location(&response);
    assert!(signup.starts_with("/signup?ticket="), "{signup}");
    let signup_cookie = session_cookie(&response);
    let signup_cookie = Some(signup_cookie.as_str());
    let (_, html) = send(&app, get_req(&signup, signup_cookie)).await;
    assert!(html.contains("value=\"alice-smith\""), "{html}");
    assert!(html.contains("alice@example.com"), "{html}");
    let ticket = hidden_field(&html, "ticket");

    for (login, says) in [("Not Valid", "not valid"), ("admin", "reserved")] {
        let form = [("ticket", ticket.as_str()), ("login", login)];
        let (response, html) = send(&app, post_req("/signup", signup_cookie, &form)).await;
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(html.contains(says), "{html}");
    }
    let (response, _) = send(
        &app,
        post_req(
            "/signup",
            signup_cookie,
            &[("ticket", &ticket), ("login", "alice")],
        ),
    )
    .await;
    assert_eq!(location(&response), "/account");
    let cookie = session_cookie(&response);
    // The sign-up ticket is used up.
    let (response, _) = send(&app, get_req(&signup, signup_cookie)).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let user = registry
        .accounts
        .user_by_login("alice")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(user.identity.provider, issuer);
    assert_eq!(user.identity.subject, "subject-1");

    // The account page needs the session.
    let (response, _) = send(&app, get_req("/account", None)).await;
    assert_eq!(location(&response), "/login?return_to=%2Faccount");
    let (_, html) = send(&app, get_req("/account", Some(&cookie))).await;
    assert!(html.contains("<strong>alice</strong>"), "{html}");
    let csrf = hidden_field(&html, "csrf");

    // Creating a token shows it once; it authenticates with the chosen permissions.
    let form = [
        ("csrf", csrf.as_str()),
        ("kind", "rmod"),
        ("name", "laptop"),
        ("publish_update", "on"),
        // Not something its kind can do.
        ("manage_scopes", "on"),
    ];
    let (response, html) = send(&app, post_req("/account/tokens", Some(&cookie), &form)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let start = html.find("rmod_").unwrap();
    let secret = TokenSecret::parse(&html[start..start + 69]).unwrap();
    let token = authenticate(
        &registry.site,
        TokenKind::Rmod,
        &secret,
        jiff::Timestamp::now(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(token.grant.permissions.len(), 1);

    // A registry with its own accounts also makes tokens to manage scopes, but none for others.
    let form = [("csrf", csrf.as_str()), ("name", "scopes")];
    for (kind, made) in [("account", true), ("rpak", false)] {
        let form = [&form[..], &[("kind", kind), ("manage_scopes", "on")]].concat();
        let (_, html) = send(&app, post_req("/account/tokens", Some(&cookie), &form)).await;
        assert_eq!(html.contains(&format!("{kind}_")), made, "{html}");
    }
    let tokens = registry.site.tokens(&user.id).await.unwrap();
    let scopes = &tokens[1];
    assert_eq!(scopes.grant, Grant::full(TokenKind::Account));
    let revoked = registry.site.revoke_token(&user.id, &scopes.id).await;
    assert!(revoked.unwrap());

    // Forms without the session's CSRF token are refused.
    let forged = [
        ("csrf", "forged"),
        ("kind", "rmod"),
        ("name", "evil"),
        ("yank", "on"),
    ];
    let (response, _) = send(&app, post_req("/account/tokens", Some(&cookie), &forged)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let (response, _) = send(
        &app,
        post_req(
            &format!("/account/tokens/{}/revoke", token.id.0),
            Some(&cookie),
            &[("csrf", &csrf)],
        ),
    )
    .await;
    assert_eq!(location(&response), "/account");
    assert!(registry.site.tokens(&user.id).await.unwrap().is_empty());

    // Signing in again goes straight back, with a new session.
    let response = sign_in(&app, true).await;
    assert_eq!(location(&response), "/account");
    assert_ne!(session_cookie(&response), cookie);

    // Signing out ends the session. It goes home rather than to the sign-in page, which would
    // go straight to the only provider; this one's own session is left alone.
    let (response, _) = send(&app, post_req("/logout", Some(&cookie), &[("csrf", &csrf)])).await;
    assert_eq!(location(&response), "/");
    let (response, _) = send(&app, get_req("/account", Some(&cookie))).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn programs_get_tokens_from_the_browser() {
    let registry = Arc::new(TestRegistry {
        accounts: MemoryAccountStore::new(),
        site: MemorySiteStore::new(),
        web: WebConfig::new("http://registry.test", "test registry"),
        reserved: ReservedNames::default(),
    });
    let app = router(registry.clone());
    let now = jiff::Timestamp::now();
    let alice = UserId("alice-id".into());
    let session = Session {
        hash: TokenHash::of("session"),
        user: alice.clone(),
        login: "alice".into(),
        created_at: now,
        expires_at: now + jiff::SignedDuration::from_hours(1),
        provider_session: None,
    };
    registry.site.insert_session(session).await.unwrap();
    let cookie = format!("{SESSION_COOKIE}=session");
    let cookie = Some(cookie.as_str());

    let verifier = "the-verifier-of-the-program";
    let challenge = pkce_challenge(verifier);
    let page = |port: &str, challenge: &str, permissions: &str| {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("port", port)
            .append_pair("state", "a&state")
            .append_pair("code_challenge", challenge)
            .append_pair("name", "scribe on <laptop>")
            .append_pair("permissions", permissions)
            .finish();
        format!("/account/tokens/request?{query}")
    };
    let publishing = page("4567", &challenge, "publish_new yank");

    // Nobody is asked before signing in, which comes back here.
    let (response, _) = send(&app, get_req(&publishing, None)).await;
    let login = format!("http://registry.test{}", location(&response));
    assert_eq!(query_param(&login, "return_to"), publishing);

    // The page says who asks, and for what.
    let (response, html) = send(&app, get_req(&publishing, cookie)).await;
    assert_eq!(response.status(), StatusCode::OK, "{html}");
    let policy = &response.headers()[header::CONTENT_SECURITY_POLICY];
    assert_eq!(policy, "frame-ancestors 'none'");
    for shown in [
        "scribe on &lt;laptop&gt;",
        "Publish new packages",
        "Yank and unyank",
        "http://127.0.0.1:4567/?error=access_denied&amp;state=a%26state",
    ] {
        assert!(html.contains(shown), "{shown}: {html}");
    }
    assert!(!html.contains("Publish new versions"), "{html}");
    let csrf = hidden_field(&html, "csrf");

    let allow = |csrf: &str| {
        let form = [("csrf", csrf), ("name", "laptop")];
        post_req(&publishing, cookie, &form)
    };
    let (response, _) = send(&app, allow("forged")).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let exchange = async |code: &str, verifier: &str| {
        let body = json!({ "code": code, "code_verifier": verifier }).to_string();
        let request =
            Request::post("/api/v1/tokens").header(header::CONTENT_TYPE, "application/json");
        let (response, body) = send(&app, request.body(Body::from(body)).unwrap()).await;
        (response, serde_json::from_str::<Value>(&body).unwrap())
    };
    let code = async || {
        let (response, _) = send(&app, allow(&csrf)).await;
        let back = location(&response);
        assert!(back.starts_with("http://127.0.0.1:4567/?"), "{back}");
        assert_eq!(query_param(&back, "state"), "a&state");
        query_param(&back, "code")
    };

    // A code that someone else saw is no use to them, nor to anyone after.
    let stolen = code().await;
    for verifier in ["another-verifier", verifier] {
        let (response, body) = exchange(&stolen, verifier).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body}");
    }
    // Nor are other tickets, or codes that are too old.
    let old = Ticket {
        hash: TokenHash::of("old"),
        kind: "token_code".into(),
        payload: "{}".into(),
        expires_at: now,
    };
    registry.site.insert_ticket(old).await.unwrap();
    let (response, _) = exchange("old", verifier).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(registry.site.tokens(&alice).await.unwrap().is_empty());

    let code = code().await;
    let (response, body) = exchange(&code, verifier).await;
    assert_eq!(response.status(), StatusCode::OK, "{body}");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    let secret = TokenSecret::parse(body["token"].as_str().unwrap()).unwrap();
    let token = authenticate(&registry.site, TokenKind::Rmod, &secret, now).await;
    let token = token.unwrap().unwrap();
    assert_eq!((&token.user, token.name.as_str()), (&alice, "laptop"));
    let permissions = [Permission::PublishNew, Permission::Yank].into();
    assert_eq!(token.grant.permissions, permissions);
    let lifetime = token.expires_at.unwrap().duration_since(token.created_at);
    assert_eq!(lifetime, jiff::SignedDuration::from_hours(90 * 24));
    let (response, _) = exchange(&code, verifier).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // Requests that no program should make.
    for wrong in [
        page("0", &challenge, "yank"),
        page("65536", &challenge, "yank"),
        page("evil.test", &challenge, "yank"),
        page("4567", "short", "yank"),
        page("4567", &challenge, ""),
        page("4567", &challenge, "yank everything"),
        // No token is for both.
        page("4567", &challenge, "yank manage_scopes"),
        "/account/tokens/request".to_owned(),
    ] {
        let (response, _) = send(&app, get_req(&wrong, cookie)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{wrong}");
    }
}

#[tokio::test]
async fn scopes_are_managed_in_the_browser() {
    let issuer = oidc_issuer("subject-1").await;
    let provider = OidcProvider::discover("oidc", "SSO", &issuer, "client", "secret").await;
    let registry = Arc::new(TestRegistry {
        accounts: MemoryAccountStore::new(),
        site: MemorySiteStore::new(),
        web: WebConfig::new("http://registry.test", "test registry")
            .with_provider(provider.unwrap()),
        reserved: ReservedNames::default(),
    });
    let app = router(registry.clone());
    let now = jiff::Timestamp::now();
    let account = |login: &str, provider: &str, subject: &str| {
        let identity = Identity {
            provider: provider.into(),
            subject: subject.into(),
        };
        registry.accounts.sign_in(identity, login.into(), now)
    };
    account("alice", &issuer, "subject-1").await.unwrap();
    let bob = account("bob", "test", "bob").await.unwrap();
    let made = registry.accounts.create_scope("bobs", &bob.id, now).await;
    made.unwrap();

    // The pages need an account.
    let (response, _) = send(&app, get_req("/scopes/bobs", None)).await;
    assert_eq!(location(&response), "/login?return_to=%2Fscopes%2Fbobs");
    let cookie = session_cookie(&sign_in(&app, true).await);
    let get = async |path: &str| send(&app, get_req(path, Some(&cookie))).await;
    let (_, html) = get("/scopes").await;
    assert!(html.contains("You are not in a scope."), "{html}");
    let csrf = hidden_field(&html, "csrf");
    let post = async |path: &str, fields: &[(&str, &str)]| {
        let form = [&[("csrf", csrf.as_str())], fields].concat();
        send(&app, post_req(path, Some(&cookie), &form)).await
    };

    for (name, status, says) in [
        ("bob", StatusCode::CONFLICT, "login of someone else"),
        ("admin", StatusCode::CONFLICT, "reserved"),
        ("a/b", StatusCode::BAD_REQUEST, "cannot be a scope"),
    ] {
        let (response, html) = post("/scopes", &[("name", name)]).await;
        assert_eq!(response.status(), status);
        assert!(html.contains(says), "{html}");
        assert!(html.contains(&format!("value=\"{name}\"")), "{html}");
    }
    let (response, _) = post("/scopes", &[("name", " @acme")]).await;
    assert_eq!(location(&response), "/scopes/acme");
    let (_, html) = get("/scopes").await;
    assert!(
        html.contains(r#"<a href="/scopes/acme">@acme</a>"#),
        "{html}"
    );

    // Its admin changes the members.
    let members = async || {
        let scope = registry.accounts.scope("acme").await.unwrap().unwrap();
        let members = scope.members.into_iter();
        let members: Vec<_> = members.map(|m| (m.login.unwrap(), m.role)).collect();
        members
    };
    let alice = ("alice".to_owned(), ScopeRole::Admin);
    let bob = |role| ("bob".to_owned(), role);
    let add = "/scopes/acme/members";
    let (response, _) = post(add, &[("login", "bob")]).await;
    assert_eq!(location(&response), "/scopes/acme");
    assert_eq!(members().await, [alice.clone(), bob(ScopeRole::Member)]);
    post(add, &[("login", "bob"), ("admin", "on")]).await;
    assert_eq!(members().await, [alice.clone(), bob(ScopeRole::Admin)]);
    let remove = "/scopes/acme/members/remove";
    post(remove, &[("login", "bob")]).await;
    assert_eq!(members().await, [alice]);
    for (path, login, says) in [
        (add, "nobody", "no account with the login"),
        (remove, "alice", "must keep an admin"),
    ] {
        let (response, html) = post(path, &[("login", login)]).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(html.contains(says), "{html}");
    }

    // Others only see it, and other sites cannot send the forms.
    let (_, html) = get("/scopes/bobs").await;
    assert!(html.contains("<td>bob</td>"), "{html}");
    assert!(!html.contains("Add member"), "{html}");
    let (response, _) = post("/scopes/bobs/members", &[("login", "alice")]).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    for (path, field) in [("/scopes", "name"), (add, "login"), (remove, "login")] {
        let forged = [("csrf", "forged"), (field, "bob")];
        let (response, _) = send(&app, post_req(path, Some(&cookie), &forged)).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(members().await.len(), 1);
    let (response, _) = get("/scopes/nothing").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn bad_sign_ins_are_refused() {
    let issuer = oidc_issuer("subject-2").await;
    let provider = OidcProvider::discover("oidc", "SSO", &issuer, "client", "secret")
        .await
        .unwrap();
    let registry = Arc::new(TestRegistry {
        accounts: MemoryAccountStore::new(),
        site: MemorySiteStore::new(),
        web: WebConfig::new("http://registry.test", "test registry").with_provider(provider),
        reserved: ReservedNames::default(),
    });
    let app = router(registry);

    // An ID token for another sign-in.
    let response = sign_in(&app, false).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);

    // A state that was never issued, or is used twice.
    let (response, _) = send(
        &app,
        get_req("/auth/oidc/callback?code=x&state=unknown", None),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let (response, _) = send(&app, get_req("/auth/oidc/login", None)).await;
    let authorize = location(&response);
    let cookie = session_cookie(&response);
    let callback = format!(
        "/auth/oidc/callback?code={}&state={}",
        query_param(&authorize, "nonce"),
        query_param(&authorize, "state")
    );
    let (response, _) = send(&app, get_req(&callback, Some(&cookie))).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let (response, _) = send(&app, get_req(&callback, Some(&cookie))).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // The provider reports an error, or the provider is unknown.
    let (response, html) = send(
        &app,
        get_req(
            "/auth/oidc/callback?error=access_denied&error_description=Denied",
            None,
        ),
    )
    .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(html.contains("Denied"), "{html}");
    let (response, _) = send(&app, get_req("/auth/other/login", None)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // A discovery document naming another issuer is refused.
    let err = OidcProvider::discover("oidc", "SSO", &format!("{issuer}/sub"), "client", "secret")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("discovery"), "{err}");
}

#[tokio::test]
async fn github_identity_is_the_user_id() {
    let app = Router::new()
        .route(
            "/login/oauth/access_token",
            post(|Form(form): Form<HashMap<String, String>>| async move {
                assert_eq!(form["client_secret"], "gh-secret");
                if form["code"] == "bad" {
                    Json(json!({"error": "bad_verification_code", "error_description": "The code is wrong."}))
                } else {
                    Json(json!({"access_token": "gho_x", "token_type": "bearer"}))
                }
            }),
        )
        .route(
            "/api/user",
            get(|headers: axum::http::HeaderMap| async move {
                assert_eq!(headers[header::AUTHORIZATION], "Bearer gho_x");
                Json(json!({"id": 42, "login": "Octo_Cat", "email": null}))
            }),
        );
    let url = serve(app).await;
    let github =
        GitHubProvider::new("gh-client", "gh-secret").with_urls(&url, format!("{url}/api"));
    assert_eq!(GitHubProvider::new("a", "b").provider_id(), "github");
    assert_eq!(github.provider_id(), format!("github:{url}"));

    let start = github
        .authorize("http://registry.test/auth/github/callback", "s")
        .unwrap();
    assert!(
        start
            .url
            .starts_with(&format!("{url}/login/oauth/authorize?")),
        "{}",
        start.url
    );
    assert_eq!(query_param(&start.url, "state"), "s");
    let signed_in = github
        .finish(
            "http://registry.test/auth/github/callback",
            "good",
            &start.continuation,
        )
        .await
        .unwrap();
    assert_eq!(signed_in.identity.subject, "42");
    assert_eq!(signed_in.suggested_login.as_deref(), Some("octo-cat"));

    let err = github
        .finish(
            "http://registry.test/auth/github/callback",
            "bad",
            &start.continuation,
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("The code is wrong."), "{err}");
}

/// A stand-in for WorkOS, whose environment has `client_default` as its default application,
/// and a provider signing in with it as the application `client_id`.
async fn workos(client_id: &'static str) -> (String, WorkOsProvider) {
    let app = Router::new().route(
        "/user_management/authenticate",
        post(move |Json(body): Json<Value>| async move {
            assert_eq!(body["grant_type"], "authorization_code");
            assert_eq!(body["client_id"], client_id);
            assert_eq!(body["client_secret"], "sk_test_1");
            assert_eq!(body["code"], "the-code");
            assert!(!body["code_verifier"].as_str().unwrap().is_empty());
            Json(json!({
                "user": {
                    "object": "user",
                    "id": "user_01ABC",
                    "email": "Jane.Doe@example.com",
                    "email_verified": true,
                    "created_at": "2026-01-01T00:00:00Z",
                    "updated_at": "2026-01-01T00:00:00Z",
                },
                "access_token": jwt(json!({
                    "iss": "https://api.workos.com/user_management/client_default",
                    "client_id": client_id,
                    "sub": "user_01ABC",
                    "sid": "session_01XYZ",
                })),
                "refresh_token": "rt",
            }))
        }),
    );
    let url = serve(app).await;
    let provider = WorkOsProvider::from_credentials("sk_test_1", client_id).with_api_url(&url);
    (url, provider)
}

#[tokio::test]
async fn workos_identity_is_the_environment_and_user_id() {
    let (url, provider) = workos("client_default").await;
    let provider = provider.with_display_name("Rune account");
    assert_eq!(provider.provider_id(), "workos:client_default");
    assert_eq!(provider.display_name(), "Rune account");

    let start = provider
        .authorize("http://registry.test/auth/workos/callback", "the-state")
        .unwrap();
    assert!(
        start
            .url
            .starts_with(&format!("{url}/user_management/authorize?")),
        "{}",
        start.url
    );
    assert_eq!(query_param(&start.url, "provider"), "authkit");
    assert_eq!(query_param(&start.url, "state"), "the-state");
    assert_eq!(query_param(&start.url, "code_challenge_method"), "S256");

    let signed_in = provider
        .finish(
            "http://registry.test/auth/workos/callback",
            "the-code",
            &start.continuation,
        )
        .await
        .unwrap();
    assert_eq!(signed_in.identity.provider, "workos:client_default");
    assert_eq!(signed_in.identity.subject, "user_01ABC");
    assert_eq!(signed_in.suggested_login.as_deref(), Some("jane-doe"));
    assert_eq!(signed_in.email.as_deref(), Some("Jane.Doe@example.com"));
    assert_eq!(signed_in.provider_session.as_deref(), Some("session_01XYZ"));
}

#[tokio::test]
async fn signing_out_ends_the_workos_session() {
    let (url, provider) = workos("client_default").await;
    let registry = Arc::new(TestRegistry {
        accounts: MemoryAccountStore::new(),
        site: MemorySiteStore::new(),
        reserved: ReservedNames::default(),
        web: WebConfig::new("http://registry.test", "test registry").with_provider(provider),
    });
    let app = router(registry);
    let callback = async || {
        let (response, _) = send(&app, get_req("/auth/workos/login", None)).await;
        let state = query_param(&location(&response), "state");
        let uri = format!("/auth/workos/callback?code=the-code&state={state}");
        let cookie = session_cookie(&response);
        send(&app, get_req(&uri, Some(&cookie))).await.0
    };
    let sign_out = async |cookie: &str| {
        let (_, html) = send(&app, get_req("/account", Some(cookie))).await;
        let csrf = hidden_field(&html, "csrf");

        // Not without the session's CSRF token.
        let forged = post_req("/logout", Some(cookie), &[("csrf", "forged")]);
        let (response, _) = send(&app, forged).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);

        let form = post_req("/logout", Some(cookie), &[("csrf", &csrf)]);
        let (response, _) = send(&app, form).await;
        let logout = location(&response);
        assert!(
            logout.starts_with(&format!("{url}/user_management/sessions/logout?")),
            "{logout}"
        );
        assert_eq!(query_param(&logout, "session_id"), "session_01XYZ");
        assert_eq!(query_param(&logout, "return_to"), "http://registry.test/");
        assert_eq!(session_cookie(&response), "registry_session=");
        let (response, _) = send(&app, get_req("/account", Some(cookie))).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
    };

    // The WorkOS session is known both after signing up and after signing in again.
    let response = callback().await;
    let cookie = session_cookie(&response);
    let (_, html) = send(&app, get_req(&location(&response), Some(&cookie))).await;
    let ticket = hidden_field(&html, "ticket");
    let form = [("ticket", ticket.as_str()), ("login", "jane")];
    let (response, _) = send(&app, post_req("/signup", Some(&cookie), &form)).await;
    sign_out(&session_cookie(&response)).await;
    sign_out(&session_cookie(&callback().await)).await;

    // Without a session, there is only the home page to go to.
    let form = post_req("/logout", None, &[("csrf", "")]);
    let (response, _) = send(&app, form).await;
    assert_eq!(location(&response), "/");
}

#[tokio::test]
async fn workos_applications_of_an_environment_share_identities() {
    let callback = "http://registry.test/auth/workos/callback";
    let mut identities = Vec::new();
    for client_id in ["client_default", "client_other"] {
        let (_, provider) = workos(client_id).await;
        let provider = provider.with_environment_client_id("client_default");
        let start = provider.authorize(callback, "the-state").unwrap();
        assert_eq!(query_param(&start.url, "client_id"), client_id);
        let signed_in = provider
            .finish(callback, "the-code", &start.continuation)
            .await
            .unwrap();
        identities.push(signed_in.identity);
    }
    assert_eq!(identities[0], identities[1]);
}

#[tokio::test]
async fn workos_refuses_another_environment_client_id() {
    let callback = "http://registry.test/auth/workos/callback";
    let (_, provider) = workos("client_other").await;
    let start = provider.authorize(callback, "the-state").unwrap();
    let err = provider
        .finish(callback, "the-code", &start.continuation)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("client_default"), "{err}");
}
