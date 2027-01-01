//! The pages every registry serves to people in a browser: signing in with an identity
//! provider, choosing a login, and managing API tokens.
//!
//! | Route | |
//! |---|---|
//! | `GET /login` | the sign-in page, listing the providers |
//! | `GET /auth/{provider}/login` | starts a sign-in with a provider |
//! | `GET /auth/{provider}/callback` | where the provider sends the browser back |
//! | `GET`, `POST /signup` | choosing a login, the first time someone signs in |
//! | `GET /account` | the account and its API tokens |
//! | `POST /account/tokens` | creates a token, shown once |
//! | `POST /account/tokens/{id}/revoke` | revokes a token |
//! | `GET`, `POST /account/tokens/request` | allows a program, such as `scribe`, to have a token |
//! | `POST /api/v1/tokens` | gives the program the token, for the code it was sent |
//! | `POST /logout` | signs out, of the provider too if its sign-in belongs to the registries |
//!
//! A signed-in browser holds a session cookie, whose hash is stored as a [`Session`]. Forms
//! that change something carry a token derived from the cookie, which other sites cannot
//! read, against cross-site request forgery; the cookie is also `SameSite=Lax`.
//!
//! A sign-in, and choosing a login after it, only go on in the browser that started them: each
//! has a short-lived cookie of its own there. Otherwise anyone could start a sign-in as
//! themselves and have someone else's browser finish it, signing it in to their account.
//!
//! A registry serves these routes by implementing [`WebState`], [`SignInPages`] and [`TokenPages`],
//! and merging [`router`] into its own router. One whose accounts are kept by an accounts server
//! has no accounts to sign up for: it implements [`SignInAtServer`] instead of [`SignInPages`], and
//! merges [`sign_in_at_server_router`] and [`token_router`]. Its own pages use [`page`], so that every page has the same header and
//! style; pages are written with [`maud`], which escapes what they show.

mod at_server;
mod scopes;
mod token_request;

pub use at_server::{AccountsServer, SignInAtServer, sign_in_at_server_router};
pub use scopes::scope_router;

use crate::accounts::{AccountStore, UserId};
use crate::auth::{Grant, Permission, TokenHash, TokenKind, random_secret};
use crate::scopes::{ReservedNames, is_valid_name};
use crate::signin::{IdentityProvider, SignedIn};
use crate::site::{ProviderSession, Session, SiteStore, Ticket, TokenId, issue_token};
use crate::{Identity, StoreError};
use axum::Form;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use jiff::{SignedDuration, Timestamp};
use maud::{DOCTYPE, Html, html};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Name of the session cookie.
pub const SESSION_COOKIE: &str = "registry_session";

/// A [`Ticket`] that is only good in the browser it was made for, which holds a cookie.
struct BrowserTicket {
    /// [`Ticket::kind`].
    kind: &'static str,
    /// The path that needs the cookie, with those below it.
    path: &'static str,
    lifetime: SignedDuration,
}

/// A sign-in at the provider, whose secret is the `state`.
const SIGNIN_TICKET: BrowserTicket = BrowserTicket {
    kind: "signin",
    path: "/auth",
    lifetime: SignedDuration::from_mins(15),
};

/// Someone who signed in and has yet to choose a login.
const SIGNUP_TICKET: BrowserTicket = BrowserTicket {
    kind: "signup",
    path: "/signup",
    lifetime: SignedDuration::from_mins(30),
};

impl BrowserTicket {
    /// Name of the cookie of the ticket with `secret`. Each ticket has its own, so that
    /// sign-ins started in several tabs do not replace each other's.
    fn cookie_name(&self, secret: &str) -> String {
        format!("registry_{}_{}", self.kind, TokenHash::of(secret))
    }

    /// Stores a ticket with `secret` and `payload`.
    async fn insert<S: WebState>(
        &self,
        state: &S,
        secret: &str,
        payload: &impl Serialize,
    ) -> WebResult<()> {
        state
            .site()
            .insert_ticket(Ticket {
                hash: TokenHash::of(secret),
                kind: self.kind.to_owned(),
                payload: serde_json::to_string(payload).expect("the ticket serializes"),
                expires_at: now() + self.lifetime,
            })
            .await?;
        Ok(())
    }

    /// Gives the browser the cookie of the ticket with `secret`.
    fn give(&self, config: &WebConfig, response: &mut Response, secret: &str) {
        self.append_cookie(config, response, secret, secret, self.lifetime.as_secs());
    }

    /// Removes the cookie of the ticket with `secret` from the browser.
    fn clear(&self, config: &WebConfig, response: &mut Response, secret: &str) {
        self.append_cookie(config, response, secret, "", 0);
    }

    fn append_cookie(
        &self,
        config: &WebConfig,
        response: &mut Response,
        secret: &str,
        value: &str,
        max_age: i64,
    ) {
        response.headers_mut().append(
            header::SET_COOKIE,
            set_cookie(config, &self.cookie_name(secret), value, self.path, max_age),
        );
    }

    /// Whether the browser making a request was given the ticket with `secret`.
    fn is_held(&self, headers: &HeaderMap, secret: &str) -> bool {
        cookie(headers, &self.cookie_name(secret)) == Some(secret)
    }
}

/// How the sign-in pages behave.
#[derive(Clone)]
pub struct WebConfig {
    /// The registry's address as browsers reach it, without a trailing `/`, such as
    /// `https://mods.example.com`. Providers send the browser back to
    /// `<public_url>/auth/<provider>/callback`. An `https` URL makes cookies `Secure`.
    pub public_url: String,
    /// Name shown in page titles, such as `rmod registry`.
    pub site_name: String,
    /// Ways to sign in, in the order shown. Without any, nobody can sign in from a browser.
    pub providers: Vec<Arc<dyn IdentityProvider>>,
    /// How long a sign-in stays valid.
    pub session_lifetime: SignedDuration,
    /// Page that the header's search box sends its words to, as `?q=`. Without one, the
    /// header has no search box.
    pub search_path: Option<String>,
    /// What keeps the accounts, if it is not this server. People then sign in there, and
    /// `providers` are not used.
    pub accounts_server: Option<AccountsServer>,
}

impl WebConfig {
    pub fn new(public_url: impl Into<String>, site_name: impl Into<String>) -> Self {
        Self {
            public_url: public_url.into().trim_end_matches('/').to_owned(),
            site_name: site_name.into(),
            providers: Vec::new(),
            session_lifetime: SignedDuration::from_hours(30 * 24),
            search_path: None,
            accounts_server: None,
        }
    }

    /// Has people sign in at an accounts server.
    pub fn with_accounts_server(mut self, server: AccountsServer) -> Self {
        self.accounts_server = Some(server);
        self
    }

    /// Adds a search box to the header, sending its words to `path` as `?q=`.
    pub fn with_search(mut self, path: impl Into<String>) -> Self {
        self.search_path = Some(path.into());
        self
    }

    /// Adds a way to sign in.
    pub fn with_provider(mut self, provider: impl IdentityProvider + 'static) -> Self {
        self.providers.push(Arc::new(provider));
        self
    }

    /// The way to sign in called `name`.
    fn provider(&self, name: &str) -> Option<&dyn IdentityProvider> {
        self.providers
            .iter()
            .find(|p| p.name() == name)
            .map(|p| p.as_ref())
    }

    fn redirect_uri(&self, provider: &str) -> String {
        format!("{}/auth/{provider}/callback", self.public_url)
    }

    /// Where providers send the browser back after signing out.
    fn home_url(&self) -> String {
        format!("{}/", self.public_url)
    }

    fn secure(&self) -> bool {
        self.public_url.starts_with("https://")
    }
}

impl std::fmt::Debug for WebConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let providers: Vec<&str> = self.providers.iter().map(|p| p.name()).collect();
        f.debug_struct("WebConfig")
            .field("public_url", &self.public_url)
            .field("site_name", &self.site_name)
            .field("providers", &providers)
            .field("session_lifetime", &self.session_lifetime)
            .field("search_path", &self.search_path)
            .field("accounts_server", &self.accounts_server)
            .finish()
    }
}

/// What every page needs from a site.
pub trait WebState: Send + Sync + 'static {
    type Site: SiteStore + 'static;

    /// The browsers signed in to the site, and the tokens made on it.
    fn site(&self) -> &Self::Site;

    fn web(&self) -> &WebConfig;
}

/// What signing in with a provider needs, and choosing a login: the server that keeps the accounts.
pub trait SignInPages: WebState {
    type Accounts: AccountStore + 'static;

    fn accounts(&self) -> &Self::Accounts;

    /// Names that nobody can sign up with.
    fn reserved_names(&self) -> &ReservedNames;
}

/// What the account page needs.
pub trait TokenPages: WebState {
    /// What the tokens of the site are for: which registry it is, or [`TokenKind::Account`] for an
    /// accounts server.
    fn kind(&self) -> TokenKind;
}

/// The kinds of token made on the pages of a site: its own, and one to manage scopes if it keeps
/// them.
fn token_kinds(state: &impl TokenPages) -> Vec<TokenKind> {
    let kind = state.kind();
    if kind == TokenKind::Account || state.web().accounts_server.is_some() {
        vec![kind]
    } else {
        vec![kind, TokenKind::Account]
    }
}

/// The routes of a server that keeps accounts: signing in, the account page, and scopes.
pub fn router<S: SignInPages + TokenPages>(state: Arc<S>) -> Router {
    sign_in_router(state.clone())
        .merge(token_router(state.clone()))
        .merge(scope_router(state))
}

/// The routes to manage the account's tokens.
pub fn token_router<S: TokenPages>(state: Arc<S>) -> Router {
    Router::new()
        .route("/account", get(account_page::<S>))
        .route("/account/tokens", post(create_token::<S>))
        .route("/account/tokens/{id}/revoke", post(revoke_token::<S>))
        .with_state(state.clone())
        .merge(token_request::router(state))
}

/// The routes to sign in with a provider, to choose a login, and to sign out.
pub fn sign_in_router<S: SignInPages>(state: Arc<S>) -> Router {
    Router::new()
        .route("/login", get(login_page::<S>))
        .route("/auth/{provider}/login", get(start_signin::<S>))
        .route("/auth/{provider}/callback", get(callback::<S>))
        .route("/signup", get(signup_page::<S>).post(signup::<S>))
        .route("/logout", post(logout::<S>))
        .with_state(state)
}

/// A page answering a request that failed.
#[derive(Debug)]
pub struct WebError {
    status: StatusCode,
    message: String,
}

impl WebError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }
}

impl From<StoreError> for WebError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Conflict(message) => Self::new(StatusCode::CONFLICT, message),
            StoreError::Unavailable(source) => {
                tracing::warn!("store cannot be reached: {source}");
                Self::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "This does not work right now. Try again later.",
                )
            }
            StoreError::Backend(source) => {
                tracing::error!("store failed: {source}");
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong.")
            }
        }
    }
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        let reason = self.status.canonical_reason().unwrap_or("Error");
        let body = document(
            reason,
            None,
            html! {
                h1 { (reason) }
                p { (self.message) }
                p { a href="/" { "Home" } " \u{b7} " a href="/login" { "Sign in" } }
            },
        );
        (self.status, body).into_response()
    }
}

pub type WebResult<T = Response> = Result<T, WebError>;

/// The style of every page. Colors follow the browser's light or dark preference.
const STYLE: &str = r#"
:root{color-scheme:light dark;--fg:#1d1d1f;--muted:#6b6b70;--bg:#fff;--panel:#f5f5f7;--line:#e2e2e6;--accent:#5b3cc4;--danger:#b00020}
@media (prefers-color-scheme:dark){:root{--fg:#ececf0;--muted:#a0a0a8;--bg:#141418;--panel:#1f1f25;--line:#33333b;--accent:#a68cff;--danger:#ff6b81}}
*{box-sizing:border-box}
body{margin:0;font-family:system-ui,sans-serif;line-height:1.55;color:var(--fg);background:var(--bg)}
a{color:var(--accent);text-decoration:none}a:hover{text-decoration:underline}
header{display:flex;align-items:center;gap:1rem;padding:.7rem 1.2rem;border-bottom:1px solid var(--line);flex-wrap:wrap}
header .site{font-weight:700;color:var(--fg)}
header form{flex:1;min-width:10rem;max-width:28rem}
header nav{margin-left:auto}
main{max-width:56rem;margin:2rem auto;padding:0 1.2rem}
h1{margin:.2rem 0 .6rem;font-size:1.8rem}h2{margin-top:2rem;font-size:1.2rem}
input[type=text],input[type=search]{width:100%;padding:.45rem .6rem;border:1px solid var(--line);border-radius:6px;background:var(--bg);color:var(--fg);font:inherit}
button,.button{display:inline-block;padding:.4rem .9rem;border:1px solid var(--line);border-radius:6px;background:var(--panel);color:var(--fg);font:inherit;cursor:pointer}
button:hover,.button:hover{border-color:var(--accent);text-decoration:none}
table{border-collapse:collapse;width:100%}td,th{text-align:left;padding:.4rem .5rem;border-bottom:1px solid var(--line)}th{color:var(--muted);font-weight:500}
code,pre{font-family:ui-monospace,monospace;font-size:.9em;background:var(--panel);border-radius:4px}
code{padding:.1rem .3rem;word-break:break-all}pre{padding:.8rem 1rem;overflow-x:auto}
.muted{color:var(--muted)}.error{color:var(--danger)}
.notice{border:1px solid var(--danger);border-radius:6px;padding:.5rem .8rem;color:var(--danger)}
.tag{display:inline-block;padding:0 .45rem;border-radius:999px;background:var(--panel);border:1px solid var(--line);font-size:.85em;color:var(--muted);vertical-align:middle}
"#;

/// A whole HTML document titled `title`, with `header` above `content`.
fn document(title: &str, header: Option<Html>, content: Html) -> Html {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) }
                style { (Html::from_already_escaped_const(STYLE)) }
            }
            body {
                @if let Some(header) = header { (header) }
                main { (content) }
            }
        }
    }
}

/// A page of the registry: the header (with `login`, the signed-in account, if any) above
/// `content`. `title` comes before the site's name in the browser's title; an empty one
/// leaves only the site's name.
pub fn page(config: &WebConfig, login: Option<&str>, title: &str, content: Html) -> Html {
    let full_title = if title.is_empty() {
        config.site_name.clone()
    } else {
        format!("{title} \u{b7} {}", config.site_name)
    };
    let header = html! {
        header {
            a.site href="/" { (config.site_name) }
            @if let Some(search) = &config.search_path {
                form method="get" action=(search) role="search" {
                    input type="search" name="q" placeholder="Search" aria-label="Search";
                }
            }
            nav {
                @if let Some(login) = login {
                    a href="/account" { (login) }
                } @else {
                    a href="/login" { "Sign in" }
                }
            }
        }
    };
    document(&full_title, Some(header), content)
}

/// The login of the account signed in in the browser making the request, if any.
pub async fn signed_in_login(
    site: &impl SiteStore,
    headers: &HeaderMap,
) -> WebResult<Option<String>> {
    let signed_in = current_user(site, headers).await?;
    Ok(signed_in.map(|user| user.login))
}

/// Where to go after signing in: a path on this site, or the account page.
fn safe_return_to(return_to: Option<&str>) -> String {
    match return_to {
        Some(path)
            if path.starts_with('/')
                && !path.starts_with("//")
                && !path.contains('\\')
                && !path.chars().any(char::is_control) =>
        {
            path.to_owned()
        }
        _ => "/account".to_owned(),
    }
}

fn now() -> Timestamp {
    Timestamp::now()
}

/// The value of the cookie `name` in a request.
pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

/// A `Set-Cookie` header for the paths below `path`. One with a `max_age` (in seconds) of 0 removes
/// the cookie.
pub fn set_cookie(
    config: &WebConfig,
    name: &str,
    value: &str,
    path: &str,
    max_age: i64,
) -> HeaderValue {
    let secure = if config.secure() { "; Secure" } else { "" };
    HeaderValue::from_str(&format!(
        "{name}={value}; Path={path}; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}"
    ))
    .expect("the cookie is a valid header value")
}

fn session_cookie(config: &WebConfig, value: &str, max_age: i64) -> HeaderValue {
    set_cookie(config, SESSION_COOKIE, value, "/", max_age)
}

/// The token that forms of the session with cookie `secret` must carry.
fn csrf_token(secret: &str) -> String {
    let digest = Sha256::digest(format!("csrf:{secret}").as_bytes());
    TokenHash::from_bytes(digest.into()).to_string()
}

/// The signed-in account of a request, with what is needed of its session.
pub struct SignedInUser {
    pub id: UserId,
    pub login: String,
    /// The token that forms must carry, as `csrf`.
    pub csrf: String,
    /// The session of the browser.
    pub session: Session,
}

/// The account signed in in the browser making the request, if any.
pub async fn current_user(
    site: &impl SiteStore,
    headers: &HeaderMap,
) -> WebResult<Option<SignedInUser>> {
    let Some(secret) = cookie(headers, SESSION_COOKIE) else {
        return Ok(None);
    };
    let Some(session) = site.session(&TokenHash::of(secret), now()).await? else {
        return Ok(None);
    };
    Ok(Some(SignedInUser {
        id: session.user.clone(),
        login: session.login.clone(),
        csrf: csrf_token(secret),
        session,
    }))
}

/// The signed-in account, or a redirect to the sign-in page coming back to `here`, a path.
pub async fn require_user<S: WebState>(
    state: &S,
    headers: &HeaderMap,
    here: &str,
) -> WebResult<Result<SignedInUser, Response>> {
    Ok(match current_user(state.site(), headers).await? {
        Some(user) => Ok(user),
        None => Err(Redirect::to(&format!(
            "/login?return_to={}",
            url::form_urlencoded::byte_serialize(here.as_bytes()).collect::<String>()
        ))
        .into_response()),
    })
}

/// Checks what a form `sent` as its `csrf`, so that no other site can send it.
fn check_csrf(user: &SignedInUser, sent: &str) -> WebResult<()> {
    if sent == user.csrf {
        Ok(())
    } else {
        Err(WebError::new(
            StatusCode::FORBIDDEN,
            "The form has expired. Go back, reload the page and try again.",
        ))
    }
}

/// Starts a session for the account `user` with `login`, and sends the browser to `return_to`.
async fn start_session<S: WebState>(
    state: &S,
    user: UserId,
    login: String,
    provider_session: Option<ProviderSession>,
    return_to: &str,
) -> WebResult {
    let secret = random_secret();
    let created_at = now();
    let lifetime = state.web().session_lifetime;
    state
        .site()
        .insert_session(Session {
            hash: TokenHash::of(&secret),
            user,
            login,
            created_at,
            expires_at: created_at + lifetime,
            provider_session,
        })
        .await?;
    let mut response = Redirect::to(return_to).into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie(state.web(), &secret, lifetime.as_secs()),
    );
    Ok(response)
}

#[derive(Deserialize)]
struct ReturnTo {
    return_to: Option<String>,
}

async fn login_page<S: SignInPages>(
    State(state): State<Arc<S>>,
    Query(query): Query<ReturnTo>,
) -> WebResult {
    let config = state.web();
    let return_to = safe_return_to(query.return_to.as_deref());
    let encoded: String = url::form_urlencoded::byte_serialize(return_to.as_bytes()).collect();
    if let [only] = config.providers.as_slice() {
        return Ok(
            Redirect::to(&format!("/auth/{}/login?return_to={encoded}", only.name()))
                .into_response(),
        );
    }
    let content = html! {
        h1 { "Sign in to the " (config.site_name) }
        @if config.providers.is_empty() {
            p { "This registry has no way to sign in from a browser. Ask its operator for a token." }
        }
        @for provider in &config.providers {
            p {
                a.button href=(format!("/auth/{}/login?return_to={encoded}", provider.name())) {
                    "Sign in with " (provider.display_name())
                }
            }
        }
    };
    Ok(page(config, None, "Sign in", content).into_response())
}

#[derive(Serialize, Deserialize)]
struct SigninTicket {
    provider: String,
    continuation: String,
    return_to: String,
}

async fn start_signin<S: SignInPages>(
    State(state): State<Arc<S>>,
    Path(provider_name): Path<String>,
    Query(query): Query<ReturnTo>,
) -> WebResult {
    let config = state.web();
    let provider = config
        .provider(&provider_name)
        .ok_or_else(|| WebError::new(StatusCode::NOT_FOUND, "No such way to sign in."))?;
    let secret = random_secret();
    let authorization = provider
        .authorize(&config.redirect_uri(&provider_name), &secret)
        .map_err(|e| {
            tracing::error!("cannot start a sign-in with {provider_name}: {e}");
            WebError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Cannot sign in right now.",
            )
        })?;
    let payload = SigninTicket {
        provider: provider_name,
        continuation: authorization.continuation,
        return_to: safe_return_to(query.return_to.as_deref()),
    };
    SIGNIN_TICKET.insert(&*state, &secret, &payload).await?;
    let mut response = Redirect::to(&authorization.url).into_response();
    SIGNIN_TICKET.give(config, &mut response, &secret);
    Ok(response)
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SignupTicket {
    identity: Identity,
    suggested_login: Option<String>,
    email: Option<String>,
    provider_session: Option<ProviderSession>,
    return_to: String,
}

async fn callback<S: SignInPages>(
    State(state): State<Arc<S>>,
    Path(provider_name): Path<String>,
    headers: HeaderMap,
    Query(query): Query<CallbackQuery>,
) -> Response {
    // The sign-in this browser started, which is over whether it succeeds or not.
    let started = query
        .state
        .clone()
        .filter(|secret| SIGNIN_TICKET.is_held(&headers, secret));
    let mut response = finish_signin(&*state, provider_name, query, started.is_some())
        .await
        .into_response();
    if let Some(secret) = started {
        SIGNIN_TICKET.clear(state.web(), &mut response, &secret);
    }
    response
}

/// Answers the browser coming back from the provider. `started_here` is whether it is the
/// browser that started the sign-in.
async fn finish_signin<S: SignInPages>(
    state: &S,
    provider_name: String,
    query: CallbackQuery,
    started_here: bool,
) -> WebResult {
    let config = state.web();
    if let Some(error) = query.error {
        let detail = query.error_description.unwrap_or(error);
        return Err(WebError::bad_request(format!(
            "The sign-in was not completed: {detail}"
        )));
    }
    let (Some(code), Some(secret)) = (query.code, query.state) else {
        return Err(WebError::bad_request("The sign-in answer is incomplete."));
    };
    let expired = || {
        WebError::bad_request(
            "This sign-in has expired, was already used, or was started in another browser. \
             Sign in again.",
        )
    };
    // Checked before taking the ticket, which stays good for the browser that started it.
    if !started_here {
        return Err(expired());
    }
    let ticket = state
        .site()
        .take_ticket(&TokenHash::of(&secret), SIGNIN_TICKET.kind, now())
        .await?
        .ok_or_else(expired)?;
    let ticket: SigninTicket = serde_json::from_str(&ticket.payload).map_err(|_| expired())?;
    if ticket.provider != provider_name {
        return Err(expired());
    }
    let provider = config
        .provider(&provider_name)
        .ok_or_else(|| WebError::new(StatusCode::NOT_FOUND, "No such way to sign in."))?;
    let signed_in: SignedIn = provider
        .finish(
            &config.redirect_uri(&provider_name),
            &code,
            &ticket.continuation,
        )
        .await
        .map_err(|e| {
            tracing::warn!("sign-in with {provider_name} failed: {e}");
            WebError::new(StatusCode::BAD_GATEWAY, format!("The sign-in failed: {e}"))
        })?;
    let provider_session = signed_in.provider_session.map(|id| ProviderSession {
        provider: provider_name,
        id,
    });

    if let Some(user) = state
        .accounts()
        .user_by_identity(&signed_in.identity)
        .await?
    {
        return start_session(
            state,
            user.id,
            user.login,
            provider_session,
            &ticket.return_to,
        )
        .await;
    }

    // First sign-in: the person chooses a login before the account is made.
    let payload = SignupTicket {
        identity: signed_in.identity,
        suggested_login: signed_in.suggested_login,
        email: signed_in.email,
        provider_session,
        return_to: ticket.return_to,
    };
    let secret = random_secret();
    SIGNUP_TICKET.insert(state, &secret, &payload).await?;
    let mut response = Redirect::to(&format!("/signup?ticket={secret}")).into_response();
    SIGNUP_TICKET.give(config, &mut response, &secret);
    Ok(response)
}

#[derive(Deserialize)]
struct SignupQuery {
    ticket: String,
}

async fn signup_ticket<S: WebState>(
    state: &S,
    headers: &HeaderMap,
    secret: &str,
) -> WebResult<SignupTicket> {
    let expired = || {
        WebError::bad_request(
            "This sign-up has expired or was started in another browser. Sign in again.",
        )
    };
    if !SIGNUP_TICKET.is_held(headers, secret) {
        return Err(expired());
    }
    let ticket = state
        .site()
        .ticket(&TokenHash::of(secret), SIGNUP_TICKET.kind, now())
        .await?
        .ok_or_else(expired)?;
    serde_json::from_str(&ticket.payload).map_err(|_| expired())
}

fn signup_form(
    config: &WebConfig,
    secret: &str,
    login: &str,
    email: Option<&str>,
    error: Option<&str>,
) -> Html {
    let content = html! {
        h1 { "Welcome to the " (config.site_name) }
        @if let Some(email) = email {
            p { "Signed in as " (email) "." }
        }
        p {
            "Choose your login. It is shown on what you publish, and cannot be changed "
            "later: 1 to 39 lowercase letters, digits and " code { "-" } "."
        }
        @if let Some(error) = error {
            p.error { (error) }
        }
        form method="post" action="/signup" {
            input type="hidden" name="ticket" value=(secret);
            p {
                input type="text" name="login" value=(login) required maxlength="39"
                    pattern="[a-z0-9]+(-[a-z0-9]+)*" autofocus;
            }
            p { button type="submit" { "Create account" } }
        }
    };
    page(config, None, "Sign up", content)
}

async fn signup_page<S: SignInPages>(
    State(state): State<Arc<S>>,
    headers: HeaderMap,
    Query(query): Query<SignupQuery>,
) -> WebResult {
    let ticket = signup_ticket(&*state, &headers, &query.ticket).await?;
    Ok(signup_form(
        state.web(),
        &query.ticket,
        ticket.suggested_login.as_deref().unwrap_or(""),
        ticket.email.as_deref(),
        None,
    )
    .into_response())
}

#[derive(Deserialize)]
struct SignupForm {
    ticket: String,
    login: String,
}

async fn signup<S: SignInPages>(
    State(state): State<Arc<S>>,
    headers: HeaderMap,
    Form(form): Form<SignupForm>,
) -> WebResult {
    let ticket = signup_ticket(&*state, &headers, &form.ticket).await?;
    let login = form.login.trim().to_owned();
    let again = |error: &str| {
        Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            signup_form(
                state.web(),
                &form.ticket,
                &login,
                ticket.email.as_deref(),
                Some(error),
            ),
        )
            .into_response())
    };
    if !is_valid_name(&login) {
        return again("That login is not valid.");
    }
    if state.reserved_names().contains(&login) {
        return again("That login is reserved.");
    }
    let user = match state
        .accounts()
        .sign_in(ticket.identity.clone(), login.clone(), now())
        .await
    {
        Ok(user) => user,
        Err(StoreError::Conflict(_)) => return again("That login is taken."),
        Err(e) => return Err(e.into()),
    };
    state
        .site()
        .take_ticket(&TokenHash::of(&form.ticket), SIGNUP_TICKET.kind, now())
        .await?;
    let mut response = start_session(
        &*state,
        user.id,
        user.login,
        ticket.provider_session,
        &ticket.return_to,
    )
    .await?;
    SIGNUP_TICKET.clear(state.web(), &mut response, &form.ticket);
    Ok(response)
}

/// The permissions offered when creating a token, with their names in the form and their labels.
const PERMISSIONS: [(Permission, &str, &str); 4] = [
    (
        Permission::PublishNew,
        "publish_new",
        "Publish new packages",
    ),
    (
        Permission::PublishUpdate,
        "publish_update",
        "Publish new versions of packages",
    ),
    (Permission::Yank, "yank", "Yank and unyank versions"),
    (
        Permission::ManageScopes,
        "manage_scopes",
        "Create scopes and change who is in them",
    ),
];

/// Where the scopes of the site's accounts are managed.
fn scopes_url(config: &WebConfig) -> String {
    match &config.accounts_server {
        Some(server) => format!("{}/scopes", server.url),
        None => "/scopes".to_owned(),
    }
}

async fn render_account<S: TokenPages>(
    state: &S,
    user: &SignedInUser,
    created: Option<(&str, &str)>,
) -> WebResult {
    let config = state.web();
    let tokens = state.site().tokens(&user.id).await?;
    let login = &user.login;
    let csrf = html! { input type="hidden" name="csrf" value=(user.csrf); };
    let date = |t: Timestamp| t.strftime("%Y-%m-%d").to_string();
    let content = html! {
        h1 { (login) }
        p { "Signed in to the " (config.site_name) " as " strong { (login) } "." }
        form method="post" action="/logout" {
            (csrf)
            button type="submit" { "Sign out" }
        }
        @if let Some((name, secret)) = created {
            h2 { "New token \u{201c}" (name) "\u{201d}" }
            p { "Copy it now: it is not shown again." }
            p { code #token { (secret) } }
            p { "To use it from the command line: " code { "scribe login --paste" } "." }
        }
        p { a href=(scopes_url(config)) { "Scopes" } ", which packages are named in" }
        h2 { "API tokens" }
        @if tokens.is_empty() {
            p.muted { "You have no tokens." }
        } @else {
            table {
                tr { th { "Name" } th { "For" } th { "Can" } th { "Created" } th { "Last used" } th { "Expires" } th {} }
                @for token in &tokens {
                    @let permissions: Vec<&str> = PERMISSIONS
                        .iter()
                        .filter(|(permission, ..)| token.grant.permissions.contains(permission))
                        .map(|(_, name, _)| *name)
                        .collect();
                    tr {
                        td { (token.name) }
                        td { (token.grant.kind) }
                        td { (permissions.join(", ")) }
                        td { (date(token.created_at)) }
                        td { (token.last_used_at.map(date).unwrap_or_else(|| "never".to_owned())) }
                        td { (token.expires_at.map(date).unwrap_or_else(|| "never".to_owned())) }
                        td {
                            form method="post" action=(format!("/account/tokens/{}/revoke", token.id.0)) {
                                (csrf)
                                button type="submit" { "Revoke" }
                            }
                        }
                    }
                }
            }
        }
        @for kind in token_kinds(state) {
            h2 {
                @if kind == TokenKind::Account { "Create a token to manage scopes" }
                @else { "Create a token" }
            }
            form method="post" action="/account/tokens" {
                (csrf)
                input type="hidden" name="kind" value=(kind);
                p {
                    input type="text" name="name" placeholder="Name, such as the machine using it"
                        required maxlength="64";
                }
                @for (permission, name, label) in PERMISSIONS {
                    @if kind.permissions().contains(&permission) {
                        p { label {
                            input type="checkbox" name=(name) value="on" checked;
                            " " (label)
                        } }
                    }
                }
                p { button type="submit" { "Create token" } }
            }
        }
    };
    Ok(page(config, Some(login), login, content).into_response())
}

async fn account_page<S: TokenPages>(State(state): State<Arc<S>>, headers: HeaderMap) -> WebResult {
    let user = match require_user(&*state, &headers, "/account").await? {
        Ok(user) => user,
        Err(redirect) => return Ok(redirect),
    };
    render_account(&*state, &user, None).await
}

/// The name of a token, as a form `sent` it.
fn token_name(sent: &str) -> WebResult<&str> {
    let name = sent.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(WebError::bad_request(
            "A token needs a name of at most 64 characters.",
        ));
    }
    Ok(name)
}

#[derive(Deserialize)]
struct TokenForm {
    csrf: String,
    kind: String,
    name: String,
    publish_new: Option<String>,
    publish_update: Option<String>,
    yank: Option<String>,
    manage_scopes: Option<String>,
}

async fn create_token<S: TokenPages>(
    State(state): State<Arc<S>>,
    headers: HeaderMap,
    Form(form): Form<TokenForm>,
) -> WebResult {
    let user = match require_user(&*state, &headers, "/account").await? {
        Ok(user) => user,
        Err(redirect) => return Ok(redirect),
    };
    check_csrf(&user, &form.csrf)?;
    let name = token_name(&form.name)?;
    let kind = token_kinds(&*state)
        .into_iter()
        .find(|kind| kind.name() == form.kind)
        .ok_or_else(|| WebError::bad_request("There are no such tokens here."))?;
    let chosen = [
        (Permission::PublishNew, &form.publish_new),
        (Permission::PublishUpdate, &form.publish_update),
        (Permission::Yank, &form.yank),
        (Permission::ManageScopes, &form.manage_scopes),
    ];
    let permissions: BTreeSet<Permission> = chosen
        .into_iter()
        .filter(|(permission, value)| value.is_some() && kind.permissions().contains(permission))
        .map(|(permission, _)| permission)
        .collect();
    if permissions.is_empty() {
        return Err(WebError::bad_request(
            "A token must be allowed to do something.",
        ));
    }
    let grant = Grant {
        kind,
        permissions,
        packages: None,
    };
    let (_, secret) =
        issue_token(state.site(), &user.id, name.to_owned(), grant, now(), None).await?;
    let mut response = render_account(&*state, &user, Some((name, secret.as_str()))).await?;
    // The page holds a secret: keep it out of caches.
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

#[derive(Deserialize)]
struct CsrfForm {
    csrf: String,
}

async fn revoke_token<S: TokenPages>(
    State(state): State<Arc<S>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Form(form): Form<CsrfForm>,
) -> WebResult {
    let user = match require_user(&*state, &headers, "/account").await? {
        Ok(user) => user,
        Err(redirect) => return Ok(redirect),
    };
    check_csrf(&user, &form.csrf)?;
    state.site().revoke_token(&user.id, &TokenId(id)).await?;
    Ok(Redirect::to("/account").into_response())
}

/// Where to send the browser to end the session that `session` came from, if there is one. The
/// browser comes back to the home page.
pub fn sign_out_url(config: &WebConfig, session: &Session) -> Option<String> {
    let session = session.provider_session.as_ref()?;
    if let Some(server) = &config.accounts_server {
        return server.sign_out_url(session);
    }
    // The provider may have been removed from the configuration since.
    config
        .provider(&session.provider)?
        .sign_out_url(&session.id, &config.home_url())
}

/// Ends the session and goes to the home page, not `/login`: with a single provider that goes
/// straight to it, which could sign the browser back in.
async fn logout<S: WebState>(
    State(state): State<Arc<S>>,
    headers: HeaderMap,
    Form(form): Form<CsrfForm>,
) -> WebResult {
    let config = state.web();
    let mut next = "/".to_owned();
    if let Some(user) = current_user(state.site(), &headers).await? {
        check_csrf(&user, &form.csrf)?;
        if let Some(url) = sign_out_url(config, &user.session) {
            next = url;
        }
        if let Some(secret) = cookie(&headers, SESSION_COOKIE) {
            state.site().delete_session(&TokenHash::of(secret)).await?;
        }
    }
    let mut response = Redirect::to(&next).into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, session_cookie(config, "", 0));
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_reached_is_not_a_failure() {
        let error = StoreError::Unavailable("connection refused".into());
        let error = WebError::from(error);
        assert_eq!(error.status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(!error.message.contains("refused"));
    }

    #[test]
    fn return_to_stays_on_the_site() {
        assert_eq!(safe_return_to(Some("/account")), "/account");
        assert_eq!(safe_return_to(Some("/a?b=c")), "/a?b=c");
        for bad in [
            "https://evil.example",
            "//evil.example",
            "/\\evil",
            "account",
            "/a\nb",
        ] {
            assert_eq!(safe_return_to(Some(bad)), "/account", "{bad:?}");
        }
        assert_eq!(safe_return_to(None), "/account");
    }

    #[test]
    fn pages_escape_what_they_show() {
        let config = WebConfig::new("http://localhost", "<b>registry</b>").with_search("/mods");
        let html = page(&config, Some("<script>"), "x\"y", html! { p { "&" } }).into_string();
        assert!(html.contains("&lt;b&gt;registry&lt;/b&gt;"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(html.contains("<title>x&quot;y \u{b7} &lt;b&gt;"), "{html}");
        assert!(html.contains("<p>&amp;</p>"), "{html}");
        assert!(!html.contains("<script>"), "{html}");
        assert!(html.contains("action=\"/mods\""), "{html}");
    }

    #[test]
    fn reads_cookies() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; registry_session=abc"),
        );
        assert_eq!(cookie(&headers, SESSION_COOKIE), Some("abc"));
        assert_eq!(cookie(&headers, "b"), None);
    }
}
