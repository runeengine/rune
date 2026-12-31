//! The pages that sites send browsers to, and the account page.
//!
//! | Route | |
//! |---|---|
//! | `GET /` | the home page |
//! | `GET /account` | the account |
//! | `GET /authorize` | signs in to a site: sends the browser back to it with a code |
//! | `GET /sign-out` | signs out of a site, and of this server |
//!
//! Signing in with a provider and choosing a login are in [`registry_core::web`].

use crate::AccountsServer;
use accounts_api::{Authorize, SignOut};
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use jiff::{SignedDuration, Timestamp};
use maud::html;
use registry_core::web::{
    SESSION_COOKIE, SignedInUser, WebConfig, WebError, WebResult, cookie, current_user, page,
    require_user, set_cookie, sign_out_url, signed_in_login,
};
use registry_core::{AccountStore, SiteStore, Ticket, TokenHash, random_secret};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// [`Ticket::kind`] of the codes given to sites.
pub(crate) const CODE: &str = "site_code";
/// [`Ticket::kind`] of what sites sign browsers out with.
pub(crate) const SIGN_OUT: &str = "site_sign_out";

/// How long a code is valid. The browser takes it straight to the site.
const CODE_LIFETIME: SignedDuration = SignedDuration::from_mins(1);

/// The name of the site to go back to once the identity provider has signed the browser out.
const RETURN_COOKIE: &str = "accounts_return_to";

/// What a code stands for.
#[derive(Serialize, Deserialize)]
pub(crate) struct Code {
    pub site: String,
    pub code_challenge: String,
    pub user: String,
    pub login: String,
    /// Hash of the session here, and when it ends.
    pub session: String,
    pub session_expires_at: Timestamp,
}

/// What signs a browser out.
#[derive(Serialize, Deserialize)]
pub(crate) struct SignOutTicket {
    pub site: String,
    /// Hash of the session here.
    pub session: String,
}

type Shared<A, S> = State<Arc<AccountsServer<A, S>>>;

pub(crate) fn router<A: AccountStore + 'static, S: SiteStore + 'static>(
    server: Arc<AccountsServer<A, S>>,
) -> Router {
    Router::new()
        .route("/", get(home::<A, S>))
        .route("/account", get(account::<A, S>))
        .route(accounts_api::AUTHORIZE, get(authorize::<A, S>))
        .route(accounts_api::SIGN_OUT, get(sign_out::<A, S>))
        .with_state(server)
}

async fn home<A, S: SiteStore>(
    State(server): Shared<A, S>,
    headers: HeaderMap,
) -> WebResult<Response> {
    // The identity provider sends browsers here once signed out, whatever site they came from.
    let returning = cookie(&headers, RETURN_COOKIE);
    if let Some(site) = returning.and_then(|name| server.sites.named(name)) {
        let mut response = Redirect::to(&format!("{}/", site.url)).into_response();
        response
            .headers_mut()
            .append(header::SET_COOKIE, return_cookie(&server.web, "", 0));
        return Ok(response);
    }
    let login = signed_in_login(&server.site, &headers).await?;
    let content = html! {
        h1 { (server.web.site_name) }
        p { "One account to sign in to:" }
        ul {
            @for site in server.sites.iter() { li { a href=(site.url) { (site.url) } } }
        }
        @if login.is_none() { p { a.button href="/login" { "Sign in" } } }
    };
    Ok(page(&server.web, login.as_deref(), "", content).into_response())
}

async fn account<A: AccountStore + 'static, S: SiteStore + 'static>(
    State(server): Shared<A, S>,
    headers: HeaderMap,
) -> WebResult {
    let SignedInUser { login, csrf, .. } =
        match require_user(&*server, &headers, "/account").await? {
            Ok(user) => user,
            Err(redirect) => return Ok(redirect),
        };
    let content = html! {
        h1 { (login) }
        p { "Signed in to the " (server.web.site_name) " as " strong { (login) } "." }
        form method="post" action="/logout" {
            input type="hidden" name="csrf" value=(csrf);
            button type="submit" { "Sign out" }
        }
        h2 { "Where you can use it" }
        ul {
            @for site in server.sites.iter() { li { a href=(site.url) { (site.url) } } }
        }
        p.muted { "Signing out here does not sign you out there." }
    };
    Ok(page(&server.web, Some(&login), &login, content).into_response())
}

/// Whether `s` can be a PKCE challenge made with `S256`: 32 bytes in base64url without padding.
fn is_challenge(s: &str) -> bool {
    s.len() == 43
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

async fn authorize<A: AccountStore + 'static, S: SiteStore + 'static>(
    State(server): Shared<A, S>,
    headers: HeaderMap,
    Query(query): Query<Authorize>,
) -> WebResult {
    let Some(site) = server.sites.named(&query.site) else {
        return Err(WebError::not_found("No such site uses these accounts."));
    };
    if !is_challenge(&query.code_challenge) || query.state.is_empty() {
        return Err(WebError::bad_request(
            "The site did not ask to sign in the right way.",
        ));
    }
    // Signing in with a provider comes back here.
    let here = with_query(
        accounts_api::AUTHORIZE,
        &[
            ("site", &query.site),
            ("state", &query.state),
            ("code_challenge", &query.code_challenge),
        ],
    );
    let user = match require_user(&*server, &headers, &here).await? {
        Ok(user) => user,
        Err(redirect) => return Ok(redirect),
    };
    let code = random_secret();
    let payload = Code {
        site: site.name.clone(),
        code_challenge: query.code_challenge,
        user: user.id.0,
        login: user.login,
        session: user.session.hash.to_string(),
        session_expires_at: user.session.expires_at,
    };
    let ticket = Ticket {
        hash: TokenHash::of(&code),
        kind: CODE.into(),
        payload: serde_json::to_string(&payload).expect("the ticket serializes"),
        expires_at: Timestamp::now() + CODE_LIFETIME,
    };
    server.site.insert_ticket(ticket).await?;
    let callback = format!("{}{}", site.url, accounts_api::CALLBACK);
    let callback = with_query(&callback, &[("code", &code), ("state", &query.state)]);
    Ok(Redirect::to(&callback).into_response())
}

/// `base`, which has no query, with `params` as its query.
fn with_query(base: &str, params: &[(&str, &str)]) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query.extend_pairs(params);
    format!("{base}?{}", query.finish())
}

fn return_cookie(config: &WebConfig, site: &str, max_age: i64) -> HeaderValue {
    set_cookie(config, RETURN_COOKIE, site, "/", max_age)
}

/// Only the site knows the query's `session`, so that no other can sign someone out with a link.
async fn sign_out<A: AccountStore + 'static, S: SiteStore + 'static>(
    State(server): Shared<A, S>,
    headers: HeaderMap,
    Query(query): Query<SignOut>,
) -> WebResult {
    let now = Timestamp::now();
    let ticket = TokenHash::of(&query.session);
    let ticket = server.site.take_ticket(&ticket, SIGN_OUT, now).await?;
    let ticket: Option<SignOutTicket> =
        ticket.and_then(|ticket| serde_json::from_str(&ticket.payload).ok());
    let site = ticket
        .as_ref()
        .and_then(|ticket| server.sites.named(&ticket.site));
    let (Some(ticket), Some(site)) = (&ticket, site) else {
        // Signed out already, or for too long.
        return Ok(Redirect::to("/").into_response());
    };

    let mut next = format!("{}/", site.url);
    let mut cookies = Vec::new();
    if let Ok(hash) = ticket.session.parse::<TokenHash>()
        && let Some(session) = server.site.session(&hash, now).await?
    {
        server.site.delete_session(&hash).await?;
        // The provider only sends browsers back to this server, whose home page sends them on.
        if let Some(url) = sign_out_url(&server.web, &session) {
            next = url;
            cookies.push(return_cookie(&server.web, &site.name, 5 * 60));
        }
    }
    // The browser may have signed in again since, which has nothing to do with this.
    if cookie(&headers, SESSION_COOKIE).is_some()
        && current_user(&server.site, &headers).await?.is_none()
    {
        cookies.push(set_cookie(&server.web, SESSION_COOKIE, "", "/", 0));
    }
    let mut response = Redirect::to(&next).into_response();
    for cookie in cookies {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    Ok(response)
}
