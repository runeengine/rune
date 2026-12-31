//! A sign-in only finishes in the browser that started it, so that nobody can sign someone
//! else's browser in as themselves by handing over a link.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use registry_core::signin::{Authorization, BoxFuture, IdentityProvider, SignInError, SignedIn};
use registry_core::web::{SESSION_COOKIE, SignInPages, TokenPages, WebConfig, WebState, router};
use registry_core::{
    AccountStore, Identity, MemoryAccountStore, MemorySiteStore, RegistryKind, ReservedNames,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tower::ServiceExt;

/// A provider that takes the code for the person's name, and counts the codes exchanged.
struct FakeProvider {
    exchanged: Arc<AtomicUsize>,
}

impl IdentityProvider for FakeProvider {
    fn name(&self) -> &str {
        "fake"
    }

    fn display_name(&self) -> &str {
        "Fake"
    }

    fn authorize(&self, _redirect_uri: &str, state: &str) -> Result<Authorization, SignInError> {
        Ok(Authorization {
            url: format!("https://provider.test/authorize?state={state}"),
            continuation: "continuation".into(),
        })
    }

    fn finish<'a>(
        &'a self,
        _redirect_uri: &'a str,
        code: &'a str,
        _continuation: &'a str,
    ) -> BoxFuture<'a, Result<SignedIn, SignInError>> {
        self.exchanged.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            if code == "refused" {
                return Err(SignInError("refused".into()));
            }
            Ok(SignedIn {
                identity: identity(code),
                suggested_login: Some(code.to_owned()),
                email: Some(format!("{code}@example.com")),
                provider_session: None,
            })
        })
    }
}

fn identity(name: &str) -> Identity {
    Identity {
        provider: "fake".into(),
        subject: name.into(),
    }
}

struct TestRegistry {
    accounts: MemoryAccountStore,
    site: MemorySiteStore,
    web: WebConfig,
    reserved: ReservedNames,
    exchanged: Arc<AtomicUsize>,
}

impl TestRegistry {
    /// A registry at `public_url` where `mallory` has an account.
    async fn new(public_url: &str) -> Arc<Self> {
        let exchanged = Arc::new(AtomicUsize::new(0));
        let accounts = MemoryAccountStore::new();
        accounts
            .sign_in(
                identity("mallory"),
                "mallory".into(),
                jiff::Timestamp::now(),
            )
            .await
            .unwrap();
        Arc::new(Self {
            accounts,
            site: MemorySiteStore::new(),
            web: WebConfig::new(public_url, "test registry").with_provider(FakeProvider {
                exchanged: exchanged.clone(),
            }),
            reserved: ReservedNames::default(),
            exchanged,
        })
    }

    fn exchanged(&self) -> usize {
        self.exchanged.load(Ordering::Relaxed)
    }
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
    fn kind(&self) -> RegistryKind {
        RegistryKind::Rmod
    }
}

struct Cookie {
    name: String,
    value: String,
    path: String,
}

/// A browser: keeps the cookies it is given, and sends them to the paths they are for.
struct Browser {
    app: Router,
    cookies: Vec<Cookie>,
}

impl Browser {
    fn new(registry: &Arc<TestRegistry>) -> Self {
        Self {
            app: router(registry.clone()),
            cookies: Vec::new(),
        }
    }

    async fn send(&mut self, mut request: Request<Body>) -> (Response, String) {
        let path = request.uri().path().to_owned();
        let cookies: Vec<String> = self
            .cookies
            .iter()
            .filter(|cookie| {
                path.strip_prefix(cookie.path.as_str()).is_some_and(|rest| {
                    cookie.path.ends_with('/') || rest.is_empty() || rest.starts_with('/')
                })
            })
            .map(|cookie| format!("{}={}", cookie.name, cookie.value))
            .collect();
        if !cookies.is_empty() {
            request
                .headers_mut()
                .insert(header::COOKIE, cookies.join("; ").parse().unwrap());
        }
        let response = self.app.clone().oneshot(request).await.unwrap();
        for set_cookie in response.headers().get_all(header::SET_COOKIE) {
            self.store(set_cookie.to_str().unwrap());
        }
        let (parts, body) = response.into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        (
            Response::from_parts(parts, Body::empty()),
            String::from_utf8(body.to_vec()).unwrap(),
        )
    }

    fn store(&mut self, set_cookie: &str) {
        let mut parts = set_cookie.split("; ");
        let (name, value) = parts.next().unwrap().split_once('=').unwrap();
        let attributes: Vec<&str> = parts.collect();
        let path = attributes
            .iter()
            .find_map(|attribute| attribute.strip_prefix("Path="))
            .unwrap();
        self.cookies
            .retain(|cookie| cookie.name != name || cookie.path != path);
        if !attributes.contains(&"Max-Age=0") {
            self.cookies.push(Cookie {
                name: name.into(),
                value: value.into(),
                path: path.into(),
            });
        }
    }

    async fn get(&mut self, uri: &str) -> (Response, String) {
        self.send(Request::get(uri).body(Body::empty()).unwrap())
            .await
    }

    /// Sends the sign-up form.
    async fn sign_up(&mut self, ticket: &str, login: &str) -> (Response, String) {
        self.send(
            Request::post("/signup")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .body(Body::from(format!("ticket={ticket}&login={login}")))
                .unwrap(),
        )
        .await
    }

    /// Starts a sign-in, and returns where the provider sends the browser back for `name`.
    async fn start(&mut self, name: &str, return_to: &str) -> String {
        let (response, _) = self
            .get(&format!("/auth/fake/login?return_to={return_to}"))
            .await;
        let authorize = location(&response);
        let (_, state) = authorize.split_once("state=").unwrap();
        format!("/auth/fake/callback?code={name}&state={state}")
    }

    fn signed_in(&self) -> bool {
        self.cookies
            .iter()
            .any(|cookie| cookie.name == SESSION_COOKIE)
    }
}

fn location(response: &Response) -> String {
    response.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .to_owned()
}

fn assert_refused((response, html): &(Response, String)) {
    assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{html}");
    assert!(html.contains("Sign in again"), "{html}");
}

#[tokio::test]
async fn callback_needs_the_browser_that_started_the_sign_in() {
    let registry = TestRegistry::new("http://registry.test").await;
    let mut mallory = Browser::new(&registry);
    let callback = mallory.start("mallory", "/account").await;

    // Another browser, with no sign-in of its own, then with one.
    let mut victim = Browser::new(&registry);
    assert_refused(&victim.get(&callback).await);
    let own_callback = victim.start("victim", "/account").await;
    assert_refused(&victim.get(&callback).await);
    assert!(!victim.signed_in());
    // The code was not exchanged.
    assert_eq!(registry.exchanged(), 0);

    // Neither sign-in is lost to the attempts.
    let (response, _) = victim.get(&own_callback).await;
    assert!(location(&response).starts_with("/signup?ticket="));
    let (response, _) = mallory.get(&callback).await;
    assert_eq!(location(&response), "/account");
    assert!(mallory.signed_in());
    // Only the session is left, and the sign-in cannot be used again.
    assert_eq!(mallory.cookies.len(), 1);
    assert_refused(&mallory.get(&callback).await);
}

#[tokio::test]
async fn sign_up_needs_the_browser_that_signed_in() {
    let registry = TestRegistry::new("http://registry.test").await;
    let mut carol = Browser::new(&registry);
    let callback = carol.start("carol", "/account").await;
    let signup = location(&carol.get(&callback).await.0);
    let (_, ticket) = signup.split_once("ticket=").unwrap();

    let mut victim = Browser::new(&registry);
    let page = victim.get(&signup).await;
    assert!(!page.1.contains("carol"), "{}", page.1);
    assert_refused(&page);
    // As a form on another site would send it.
    assert_refused(&victim.sign_up(ticket, "victim").await);
    assert!(!victim.signed_in());
    let account = registry.accounts.user_by_login("victim").await.unwrap();
    assert!(account.is_none());

    let (_, html) = carol.get(&signup).await;
    assert!(html.contains("carol@example.com"), "{html}");
    // A login that is refused can be corrected.
    let (response, _) = carol.sign_up(ticket, "mallory").await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let (response, _) = carol.sign_up(ticket, "carol").await;
    assert_eq!(location(&response), "/account");
    assert!(carol.signed_in());
    assert_eq!(carol.cookies.len(), 1);
}

#[tokio::test]
async fn sign_ins_in_two_tabs_both_finish() {
    let registry = TestRegistry::new("http://registry.test").await;
    let mut browser = Browser::new(&registry);
    let first = browser.start("mallory", "/first").await;
    let second = browser.start("mallory", "/second").await;
    let (response, _) = browser.get(&first).await;
    assert_eq!(location(&response), "/first");
    let (response, _) = browser.get(&second).await;
    assert_eq!(location(&response), "/second");
    assert_eq!(browser.cookies.len(), 1);
}

#[tokio::test]
async fn failed_sign_ins_leave_no_cookie() {
    let registry = TestRegistry::new("http://registry.test").await;
    let mut browser = Browser::new(&registry);
    let callback = browser.start("refused", "/account").await;
    let (response, _) = browser.get(&callback).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert!(browser.cookies.is_empty());

    let callback = browser.start("mallory", "/account").await;
    let denied = callback.replace("code=mallory", "error=access_denied");
    let (response, _) = browser.get(&denied).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(browser.cookies.is_empty());
}

#[tokio::test]
async fn cookies_of_a_sign_in_are_restricted() {
    for (public_url, secure) in [("http://registry.test", false), ("https://r.test", true)] {
        let registry = TestRegistry::new(public_url).await;
        let mut browser = Browser::new(&registry);
        let (response, _) = browser.get("/auth/fake/login").await;
        let state = location(&response);
        let (_, state) = state.split_once("state=").unwrap();
        let callback = format!("/auth/fake/callback?code=carol&state={state}");
        let (signup, _) = browser.get(&callback).await;
        for (response, path, max_age) in [
            (response, "Path=/auth", "Max-Age=900"),
            (signup, "Path=/signup", "Max-Age=1800"),
        ] {
            let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
            let attributes: Vec<&str> = set_cookie.split("; ").skip(1).collect();
            for attribute in [path, max_age, "HttpOnly", "SameSite=Lax"] {
                assert!(attributes.contains(&attribute), "{set_cookie}");
            }
            assert_eq!(attributes.contains(&"Secure"), secure, "{set_cookie}");
        }
    }
}
