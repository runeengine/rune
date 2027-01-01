//! Two rmod registries sharing the accounts of one server, and a browser going between them.

use accounts_api::{CodeExchange, SignInAnswer};
use accounts_server::{AccountsServer, Sites};
use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, Uri, header};
use axum::response::Response;
use http_body_util::BodyExt;
use jiff::Timestamp;
use registry_core::accounts_client::{AccountsAnswer, AccountsRequest, AccountsTransport};
use registry_core::signin::pkce_challenge;
use registry_core::signin::{Authorization, BoxFuture, IdentityProvider, SignInError, SignedIn};
use registry_core::web::{AccountsServer as AtServer, SESSION_COOKIE, WebConfig};
use registry_core::{
    AccountDirectory, AccountStore, AccountsClient, Grant, Identity, MemoryAccountStore,
    MemoryBlobStore, MemorySiteStore, ReservedNames, ScopeRole, SiteStore, StoreError, TokenHash,
    TokenKind, TokenSecret, UserId, issue_token,
};
use rmod::Package;
use rmod_api::paths;
use rmod_registry::{MemoryPackageStore, Registry, router_with_accounts_server};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tower::ServiceExt;

const MODS_KEY: &str = "the-key-of-the-mods-which-is-long";
const MORE_KEY: &str = "the-key-of-more-mods-which-is-long";

/// A provider whose code is the person's name. It has a session of its own, as WorkOS does.
struct FakeProvider;

impl IdentityProvider for FakeProvider {
    fn name(&self) -> &str {
        "fake"
    }

    fn display_name(&self) -> &str {
        "Fake"
    }

    fn authorize(&self, _: &str, state: &str) -> Result<Authorization, SignInError> {
        Ok(Authorization {
            url: format!("https://provider.test/authorize?state={state}"),
            continuation: String::new(),
        })
    }

    fn finish<'a>(
        &'a self,
        _: &'a str,
        code: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Result<SignedIn, SignInError>> {
        Box::pin(async move {
            Ok(SignedIn {
                identity: Identity {
                    provider: "fake".into(),
                    subject: code.into(),
                },
                suggested_login: None,
                email: None,
                provider_session: Some(format!("{code}'s session")),
            })
        })
    }

    fn sign_out_url(&self, _: &str, return_to: &str) -> Option<String> {
        Some(format!("https://provider.test/logout?to={return_to}"))
    }
}

/// Hands requests to the accounts server in this process, unless it is down.
#[derive(Clone)]
struct InProcess {
    server: Router,
    down: Arc<AtomicBool>,
}

impl AccountsTransport for InProcess {
    async fn send(
        &self,
        request: AccountsRequest,
    ) -> Result<AccountsAnswer, Box<dyn std::error::Error + Send + Sync>> {
        if self.down.load(Ordering::Relaxed) {
            return Err("connection refused".into());
        }
        let builder = Request::builder()
            .uri(request.path)
            .header(header::AUTHORIZATION, format!("Bearer {}", request.key));
        let request = match request.body {
            Some(body) => builder
                .method(Method::POST)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body)),
            None => builder.body(Body::empty()),
        };
        let response = self.server.clone().oneshot(request?).await?;
        let status = response.status().as_u16();
        let body = response.into_body().collect().await?.to_bytes().to_vec();
        Ok(AccountsAnswer { status, body })
    }
}

type Mods =
    Registry<AccountsClient<InProcess>, MemorySiteStore, MemoryPackageStore, MemoryBlobStore>;

struct World {
    server: Arc<AccountsServer<MemoryAccountStore, MemorySiteStore>>,
    transport: InProcess,
    mods: Arc<Mods>,
    hosts: HashMap<&'static str, Router>,
}

impl World {
    /// The accounts server at `accounts.test`, and the registries `mods.test` and `more.test`.
    fn new() -> Self {
        let sites = Sites::parse(
            "mods=https://mods.test,more=https://more.test",
            &format!("mods={MODS_KEY},more={MORE_KEY}"),
        );
        let server = Arc::new(AccountsServer {
            accounts: MemoryAccountStore::new(),
            site: MemorySiteStore::new(),
            web: WebConfig::new("https://accounts.test", "accounts").with_provider(FakeProvider),
            reserved_names: ReservedNames::default(),
            sites: sites.unwrap(),
        });
        let accounts = accounts_server::router(server.clone());
        let transport = InProcess {
            server: accounts.clone(),
            down: Arc::default(),
        };
        let registry = |name: &str, key: &str| {
            let mut registry = Registry::new(
                AccountsClient::new(transport.clone(), key),
                MemorySiteStore::new(),
                MemoryPackageStore::new(),
                MemoryBlobStore::new(),
            );
            registry.web = WebConfig::new(format!("https://{name}.test"), name)
                .with_accounts_server(AtServer::new("https://accounts.test/", name));
            Arc::new(registry)
        };
        let mods = registry("mods", MODS_KEY);
        let more = registry("more", MORE_KEY);
        let hosts = HashMap::from([
            ("accounts.test", accounts),
            ("mods.test", router_with_accounts_server(mods.clone())),
            ("more.test", router_with_accounts_server(more)),
        ]);
        Self {
            server,
            transport,
            mods,
            hosts,
        }
    }

    fn browser(&self) -> Browser {
        Browser {
            hosts: self.hosts.clone(),
            cookies: HashMap::new(),
            person: "alice",
        }
    }

    async fn sign_up(&self, login: &str) -> UserId {
        let identity = Identity {
            provider: "fake".into(),
            subject: login.into(),
        };
        let accounts = &self.server.accounts;
        let user = accounts.sign_in(identity, login.into(), Timestamp::now());
        user.await.unwrap().id
    }
}

/// A browser of `person`, who the provider knows.
struct Browser {
    hosts: HashMap<&'static str, Router>,
    /// By host and name. Their paths are not looked at.
    cookies: HashMap<(String, String), String>,
    person: &'static str,
}

/// Where the browser ended up.
struct Page {
    url: String,
    status: StatusCode,
    html: String,
}

impl Browser {
    /// Sends one request to a site. Redirects are not followed.
    async fn send(&mut self, method: Method, url: &str, form: String) -> (Response, String) {
        let uri: Uri = url.parse().unwrap();
        let host = uri.host().unwrap().to_owned();
        let cookies: Vec<String> = self
            .cookies
            .iter()
            .filter(|((of, _), _)| *of == host)
            .map(|((_, name), value)| format!("{name}={value}"))
            .collect();
        let request = Request::builder()
            .method(method)
            .uri(uri.path_and_query().unwrap().as_str())
            .header(header::COOKIE, cookies.join("; "))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(form))
            .unwrap();
        let app = self.hosts[host.as_str()].clone();
        let (parts, body) = app.oneshot(request).await.unwrap().into_parts();
        for cookie in parts.headers.get_all(header::SET_COOKIE) {
            let cookie = cookie.to_str().unwrap();
            assert!(cookie.contains("; Secure"), "{cookie}");
            let (pair, _) = cookie.split_once(';').unwrap();
            let (name, value) = pair.split_once('=').unwrap();
            let key = (host.clone(), name.to_owned());
            if cookie.contains("Max-Age=0") {
                self.cookies.remove(&key);
            } else {
                self.cookies.insert(key, value.to_owned());
            }
        }
        let body = body.collect().await.unwrap().to_bytes().to_vec();
        let response = Response::from_parts(parts, Body::empty());
        (response, String::from_utf8(body).unwrap())
    }

    /// Goes to `url` and wherever it leads, signing in and out at the provider on the way. Returns
    /// the page there, or the first URL with `before` in it, without going there.
    async fn go(&mut self, method: Method, url: &str, form: String, before: Option<&str>) -> Page {
        let mut url = url.to_owned();
        let (mut method, mut form) = (method, form);
        for _ in 0..12 {
            if before.is_some_and(|before| url.contains(before)) {
                return Page {
                    url,
                    status: StatusCode::OK,
                    html: String::new(),
                };
            }
            if let Some(state) = url.strip_prefix("https://provider.test/authorize?state=") {
                url = format!(
                    "https://accounts.test/auth/fake/callback?code={}&state={state}",
                    self.person
                );
            } else if let Some(back) = url.strip_prefix("https://provider.test/logout?to=") {
                url = back.to_owned();
            }
            let (response, html) = self.send(method, &url, form).await;
            (method, form) = (Method::GET, String::new());
            let Some(location) = response.headers().get(header::LOCATION) else {
                let status = response.status();
                return Page { url, status, html };
            };
            let base = url::Url::parse(&url).unwrap();
            url = base.join(location.to_str().unwrap()).unwrap().into();
        }
        panic!("too many redirects: {url}");
    }

    async fn get(&mut self, url: &str) -> Page {
        self.go(Method::GET, url, String::new(), None).await
    }

    async fn post(&mut self, url: &str, form: String) -> Page {
        self.go(Method::POST, url, form, None).await
    }

    /// Starts to sign in to `mods.test`, up to where the browser comes back to it with a code.
    async fn callback(&mut self) -> String {
        let before = Some(accounts_api::CALLBACK);
        let login = "https://mods.test/login";
        let page = self.go(Method::GET, login, String::new(), before).await;
        assert!(page.url.starts_with("https://mods.test/"), "{}", page.url);
        page.url
    }

    /// Presses "Sign out" on the account page of `host`.
    async fn sign_out(&mut self, host: &str) -> Page {
        let account = self.get(&format!("https://{host}/account")).await;
        let (_, csrf) = account.html.split_once(r#"name="csrf" value=""#).unwrap();
        let csrf = format!("csrf={}", csrf.split_once('"').unwrap().0);
        self.post(&format!("https://{host}/logout"), csrf).await
    }

    fn signed_in(&self, host: &str) -> bool {
        self.cookies
            .contains_key(&(host.to_owned(), SESSION_COOKIE.to_owned()))
    }
}

#[tokio::test]
async fn one_account_signs_in_to_every_site() {
    let world = World::new();
    let mut browser = world.browser();

    // The first time, the login is chosen at the accounts server, which then goes on.
    let page = browser
        .get("https://mods.test/login?return_to=/mods?q=a")
        .await;
    assert!(
        page.url.starts_with("https://accounts.test/signup?ticket="),
        "{}",
        page.url
    );
    let ticket = page.url.split_once("ticket=").unwrap().1.to_owned();
    let form = |login: &str| format!("ticket={ticket}&login={login}");
    let signup = "https://accounts.test/signup";
    let page = browser.post(signup, form("admin")).await;
    assert!(page.html.contains("reserved"), "{}", page.html);
    let page = browser.post(signup, form("alice")).await;
    assert_eq!(page.url, "https://mods.test/mods?q=a");
    assert!(page.html.contains(r#"<a href="/account">alice</a>"#));

    // Another site asks nothing.
    let cookies = browser.cookies.len();
    let page = browser.get("https://more.test/login").await;
    assert_eq!(page.url, "https://more.test/account");
    assert!(page.html.contains("<h1>alice</h1>"), "{}", page.html);
    // Its session is the only new cookie: nothing is left of the sign-in.
    assert_eq!(browser.cookies.len(), cookies + 1);
    // Scopes are not managed with its tokens.
    assert!(page.html.contains("publish_new"), "{}", page.html);
    assert!(!page.html.contains("manage_scopes"), "{}", page.html);
    let scopes = r#"<a href="https://accounts.test/scopes">"#;
    assert!(page.html.contains(scopes), "{}", page.html);
}

#[tokio::test]
async fn scopes_are_managed_at_the_accounts_server() {
    let world = World::new();
    let alice = world.sign_up("alice").await;
    let mut browser = world.browser();
    browser.get("https://accounts.test/login").await;

    // In the browser.
    let page = browser.get("https://accounts.test/scopes").await;
    let (_, csrf) = page.html.split_once(r#"name="csrf" value=""#).unwrap();
    let csrf = csrf.split_once('"').unwrap().0;
    let form = format!("csrf={csrf}&name=team");
    let page = browser.post("https://accounts.test/scopes", form).await;
    assert_eq!(page.url, "https://accounts.test/scopes/team");
    assert_eq!(page.status, StatusCode::OK, "{}", page.html);

    // With a token made there, which is all that its tokens are for.
    let page = browser.get("https://accounts.test/account").await;
    assert!(!page.html.contains("publish_new"), "{}", page.html);
    let form = format!("csrf={csrf}&kind=account&name=laptop&manage_scopes=on");
    let page = browser.post("https://accounts.test/account/tokens", form);
    let html = page.await.html;
    let start = html.find("account_").unwrap();
    let account = TokenSecret::parse(html[start..].split_once('<').unwrap().0).unwrap();
    let now = Timestamp::now();
    let grant = Grant::full(TokenKind::Rmod);
    let issued = issue_token(&world.mods.site, &alice, "t".into(), grant, now, None).await;
    let mods: TokenSecret = issued.unwrap().1;

    let send = async |method: Method, host: &str, path: &str, key: &str| {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .body(Body::empty())
            .unwrap();
        let response = world.hosts[host].clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    };
    let me = paths::me();
    for (host, token, status) in [
        ("accounts.test", &account, StatusCode::OK),
        ("mods.test", &mods, StatusCode::OK),
        ("accounts.test", &mods, StatusCode::UNAUTHORIZED),
        ("mods.test", &account, StatusCode::UNAUTHORIZED),
    ] {
        let (found, body) = send(Method::GET, host, &me, token.as_str()).await;
        assert_eq!(found, status, "{host}: {body}");
        let named = body.contains(r#""login":"alice""#);
        assert_eq!(named, status == StatusCode::OK, "{host}: {body}");
    }
    let acme = paths::scope("acme");
    // The key of a site does not manage them either.
    for key in [mods.as_str(), MODS_KEY] {
        let (status, body) = send(Method::PUT, "accounts.test", &acme, key).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    }
    let (status, body) = send(Method::PUT, "accounts.test", &acme, account.as_str()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The registries have it, and say where to change it.
    for host in ["accounts.test", "mods.test", "more.test"] {
        let (status, body) = send(Method::GET, host, &acme, "").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body.contains(r#""login":"alice""#), "{body}");
    }
    let (_, body) = send(Method::GET, "mods.test", &paths::info(), "").await;
    assert_eq!(body, r#"{"accounts_server":"https://accounts.test"}"#);
}

#[tokio::test]
async fn each_server_gives_programs_its_own_tokens() {
    let world = World::new();
    world.sign_up("alice").await;
    let mut browser = world.browser();
    let verifier = "the-verifier-of-the-program";
    let page = |host: &str, permissions: &str| {
        format!(
            "https://{host}/account/tokens/request?port=4567&state=s&code_challenge={}\
             &name=scribe&permissions={permissions}",
            pkce_challenge(verifier)
        )
    };
    for (host, permissions, prefix) in [
        ("mods.test", "publish_new+publish_update+yank", "rmod_"),
        ("accounts.test", "manage_scopes", "account_"),
    ] {
        // Signing in on the way comes back to the page.
        let url = page(host, permissions);
        let asked = browser.get(&url).await;
        assert_eq!(asked.status, StatusCode::OK, "{}", asked.html);
        assert!(asked.url.starts_with(url.split('?').next().unwrap()));
        let (_, csrf) = asked.html.split_once(r#"name="csrf" value=""#).unwrap();
        let form = format!("csrf={}&name=laptop", csrf.split_once('"').unwrap().0);
        let back = Some("http://127.0.0.1:4567/");
        let allowed = browser.go(Method::POST, &asked.url, form, back).await;
        let (_, code) = allowed.url.split_once("?code=").unwrap();
        let code = code.split_once('&').unwrap().0;

        let body = format!(r#"{{"code":"{code}","code_verifier":"{verifier}"}}"#);
        let request = Request::post(paths::tokens())
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body));
        let response = world.hosts[host].clone().oneshot(request.unwrap()).await;
        let body = response.unwrap().into_body().collect().await.unwrap();
        let body = String::from_utf8(body.to_bytes().to_vec()).unwrap();
        assert!(
            body.starts_with(&format!(r#"{{"token":"{prefix}"#)),
            "{body}"
        );
    }
    // A registry gives none to manage scopes, nor the accounts server any to publish.
    for (host, permissions) in [("mods.test", "manage_scopes"), ("accounts.test", "yank")] {
        let refused = browser.get(&page(host, permissions)).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.html);
    }
}

#[tokio::test]
async fn signing_out_ends_the_session_of_the_site_and_the_accounts_server() {
    let world = World::new();
    world.sign_up("alice").await;
    let mut browser = world.browser();
    browser.get("https://mods.test/login").await;
    browser.get("https://more.test/login").await;
    let session = ("accounts.test".to_owned(), SESSION_COOKIE.to_owned());
    let session = TokenHash::of(&browser.cookies[&session]);

    let page = browser.sign_out("mods.test").await;
    assert_eq!(page.url, "https://mods.test/");
    assert!(!browser.signed_in("mods.test"));
    assert!(!browser.signed_in("accounts.test"));
    // Not only the cookie is gone.
    let session = world.server.site.session(&session, Timestamp::now()).await;
    assert_eq!(session.unwrap(), None);
    // The home page is itself again.
    let page = browser.get("https://accounts.test/").await;
    assert_eq!(page.url, "https://accounts.test/");
    // The other site is still signed in, and signing out there still works.
    assert!(browser.signed_in("more.test"));
    let page = browser.sign_out("more.test").await;
    assert_eq!(page.url, "https://more.test/");
    assert!(!browser.signed_in("more.test"));

    // The next sign-in asks who it is.
    browser.person = "bob";
    let page = browser.get("https://mods.test/login").await;
    assert!(page.url.starts_with("https://accounts.test/signup"));
}

#[tokio::test]
async fn sign_outs_are_only_for_who_knows_the_session() {
    let world = World::new();
    world.sign_up("alice").await;
    let mut browser = world.browser();
    browser.get("https://mods.test/login").await;
    let page = browser
        .get("https://accounts.test/sign-out?session=guess")
        .await;
    assert_eq!(page.url, "https://accounts.test/");
    assert!(browser.signed_in("accounts.test"));
}

#[tokio::test]
async fn codes_are_for_one_site_and_one_browser() {
    let world = World::new();
    world.sign_up("alice").await;
    let mut browser = world.browser();
    let url = browser.callback().await;

    // Another browser does not finish it, so nobody is signed in as someone else by a link.
    let mut victim = world.browser();
    let page = victim.get(&url).await;
    assert_eq!(page.status, StatusCode::BAD_REQUEST);
    assert!(!victim.signed_in("mods.test"));
    // The one that started it does, once.
    let page = browser.get(&url).await;
    assert_eq!(page.url, "https://mods.test/account");
    let page = browser.get(&url).await;
    assert_eq!(page.status, StatusCode::BAD_REQUEST);

    let exchange = async |code: String, code_verifier: String, key: &str| {
        let exchange = CodeExchange {
            code,
            code_verifier,
        };
        let request = AccountsRequest {
            path: accounts_api::SIGN_INS.into(),
            body: Some(serde_json::to_string(&exchange).unwrap()),
            key: key.into(),
        };
        let answer = world.transport.send(request).await.unwrap();
        assert_eq!(answer.status, 200);
        let answer: SignInAnswer = serde_json::from_slice(&answer.body).unwrap();
        answer.sign_in
    };
    // The verifier and challenge of RFC 7636.
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    let authorize =
        format!("https://accounts.test/authorize?site=mods&state=s&code_challenge={challenge}");
    for (verifier, key, valid) in [
        (verifier, MODS_KEY, true),
        (verifier, MORE_KEY, false),
        ("wrong", MODS_KEY, false),
    ] {
        let before = Some(accounts_api::CALLBACK);
        let page = browser
            .go(Method::GET, &authorize, String::new(), before)
            .await;
        let url = url::Url::parse(&page.url).unwrap();
        let (_, code) = url.query_pairs().find(|(name, _)| name == "code").unwrap();
        let signed_in = exchange(code.to_string(), verifier.into(), key).await;
        assert_eq!(signed_in.is_some(), valid, "{verifier} {key}");
        // Used up, whoever used it.
        let again = exchange(code.to_string(), verifier.into(), MODS_KEY).await;
        assert_eq!(again, None);
    }
}

#[tokio::test]
async fn only_known_sites_are_served() {
    let world = World::new();
    world.sign_up("alice").await;
    let mut browser = world.browser();
    browser.get("https://accounts.test/login").await;
    let challenge = "c".repeat(43);
    for (query, status) in [
        (
            format!("site=evil&state=s&code_challenge={challenge}"),
            StatusCode::NOT_FOUND,
        ),
        (
            "site=mods&state=s&code_challenge=short".to_owned(),
            StatusCode::BAD_REQUEST,
        ),
        (
            format!("site=mods&state=&code_challenge={challenge}"),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let url = format!("https://accounts.test/authorize?{query}");
        assert_eq!(browser.get(&url).await.status, status, "{query}");
    }

    let client = AccountsClient::new(world.transport.clone(), "not a key");
    let error = client.scope("alice").await.unwrap_err();
    assert!(error.to_string().contains("401"), "{error}");
}

#[tokio::test]
async fn sites_see_the_accounts_and_scopes() {
    let world = World::new();
    let alice = world.sign_up("alice").await;
    let bob = world.sign_up("bob").await;
    let accounts = &world.server.accounts;
    let now = Timestamp::now();
    accounts.create_scope("team", &alice, now).await.unwrap();
    let added = accounts.add_scope_members("team", std::slice::from_ref(&bob), ScopeRole::Member);
    assert!(added.await.unwrap());

    // The answers are those of the store.
    let client = &world.mods.accounts;
    for name in ["team", "other"] {
        assert_eq!(
            client.scope(name).await.unwrap(),
            accounts.scope(name).await.unwrap()
        );
        for user in [&alice, &bob, &UserId("a&b=c d".into())] {
            assert_eq!(
                client.scope_access(name, user).await.unwrap(),
                accounts.scope_access(name, user).await.unwrap()
            );
        }
    }
    let ids = [alice, UserId("missing".into()), bob];
    assert_eq!(
        client.logins(&ids).await.unwrap(),
        accounts.logins(&ids).await.unwrap()
    );
}

#[tokio::test]
async fn mods_are_published_by_the_accounts_of_the_server() {
    let world = World::new();
    let alice = world.sign_up("alice").await;
    let now = Timestamp::now();
    let accounts = &world.server.accounts;
    accounts.create_scope("alice", &alice, now).await.unwrap();
    let grant = Grant::full(TokenKind::Rmod);
    let issued = issue_token(&world.mods.site, &alice, "t".into(), grant, now, None).await;
    let token: TokenSecret = issued.unwrap().1;

    let send = async |method: Method, path: &str, body: Vec<u8>| {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {}", token.as_str()))
            .body(Body::from(body))
            .unwrap();
        let app = world.hosts["mods.test"].clone();
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    };
    let archive = |version: &str| {
        let manifest =
            format!("[mod]\nname = \"@alice/ui\"\nversion = \"{version}\"\nentry = \"mod.wasm\"\n");
        let package = Package::new(manifest, b"code".to_vec());
        package.unwrap().to_archive()
    };
    let (status, body) = send(Method::PUT, &paths::mods(), archive("1.0.0")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let details = paths::mod_details("@alice/ui");
    let (_, body) = send(Method::GET, &details, Vec::new()).await;
    assert!(body.contains(r#""login":"alice""#), "{body}");

    // Scopes are not changed here.
    for (method, path) in [
        (Method::PUT, paths::scope("new")),
        (Method::PUT, paths::scope_members("alice")),
        (Method::DELETE, paths::scope_members("alice")),
    ] {
        let (status, body) = send(method, &path, Vec::new()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert!(body.contains("https://accounts.test"), "{body}");
    }
    let (status, _) = send(Method::GET, &paths::scope("alice"), Vec::new()).await;
    assert_eq!(status, StatusCode::OK);

    // Without the server, mods can be read but not published.
    world.transport.down.store(true, Ordering::Relaxed);
    let (status, _) = send(Method::PUT, &paths::mods(), archive("1.0.1")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (status, body) = send(Method::GET, &details, Vec::new()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.contains("published_by"), "{body}");
    let error = world.mods.accounts.scope("alice").await.unwrap_err();
    assert!(matches!(error, StoreError::Unavailable(_)));
}

#[tokio::test]
async fn signing_in_waits_for_the_accounts_server() {
    let world = World::new();
    world.sign_up("alice").await;
    let mut browser = world.browser();
    let url = browser.callback().await;
    world.transport.down.store(true, Ordering::Relaxed);
    let page = browser.get(&url).await;
    assert_eq!(page.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(!browser.signed_in("mods.test"));
}
