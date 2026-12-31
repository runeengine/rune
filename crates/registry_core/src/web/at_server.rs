//! Signing in to a site whose accounts an accounts server keeps.
//!
//! The browser goes there and comes back with a code, which the site exchanges for the account,
//! server to server. The site then has a session of its own.

use super::{
    ReturnTo, SIGNIN_TICKET, WebConfig, WebError, WebResult, WebState, logout, now, safe_return_to,
    start_session,
};
use crate::accounts_client::{AccountsClient, AccountsTransport};
use crate::auth::{TokenHash, random_secret};
use crate::signin::{Pkce, url_with_query};
use crate::site::{ProviderSession, SiteStore};
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Name that sessions at the accounts server have as a [`ProviderSession::provider`].
const PROVIDER: &str = "accounts";

/// Where a site's accounts are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountsServer {
    /// Its address as browsers reach it, without a trailing `/`.
    pub url: String,
    /// The name it knows this site by.
    pub site: String,
}

impl AccountsServer {
    pub fn new(url: impl Into<String>, site: impl Into<String>) -> Self {
        Self {
            url: url.into().trim_end_matches('/').to_owned(),
            site: site.into(),
        }
    }

    /// Where to send the browser to sign out of the accounts server too, if `session` is there.
    pub(super) fn sign_out_url(&self, session: &ProviderSession) -> Option<String> {
        if session.provider != PROVIDER {
            return None;
        }
        let url = format!("{}{}", self.url, accounts_api::SIGN_OUT);
        url_with_query(&url, &[("session", &session.id)]).ok()
    }
}

/// What signing in at an accounts server needs of a site, besides [`WebConfig::accounts_server`].
pub trait SignInAtServer: WebState {
    type Transport: AccountsTransport + 'static;

    fn accounts_client(&self) -> &AccountsClient<Self::Transport>;
}

/// The routes to sign in at an accounts server, and to sign out.
pub fn sign_in_at_server_router<S: SignInAtServer>(state: Arc<S>) -> Router {
    Router::new()
        .route("/login", get(login::<S>))
        .route(accounts_api::CALLBACK, get(callback::<S>))
        .route("/logout", post(logout::<S>))
        .with_state(state)
}

/// What is kept while the browser is at the accounts server.
#[derive(Serialize, Deserialize)]
struct Started {
    code_verifier: String,
    return_to: String,
}

fn server(config: &WebConfig) -> WebResult<&AccountsServer> {
    config.accounts_server.as_ref().ok_or_else(|| {
        tracing::error!("the address of the accounts server is not set");
        cannot_sign_in()
    })
}

fn cannot_sign_in() -> WebError {
    WebError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Cannot sign in right now.",
    )
}

async fn login<S: SignInAtServer>(
    State(state): State<Arc<S>>,
    Query(query): Query<ReturnTo>,
) -> WebResult {
    let config = state.web();
    let server = server(config)?;
    let secret = random_secret();
    let pkce = Pkce::generate();
    let url = url_with_query(
        &format!("{}{}", server.url, accounts_api::AUTHORIZE),
        &[
            ("site", &server.site),
            ("state", &secret),
            ("code_challenge", &pkce.challenge),
        ],
    )
    .map_err(|e| {
        tracing::error!("cannot start a sign-in at the accounts server: {e}");
        cannot_sign_in()
    })?;
    let started = Started {
        code_verifier: pkce.verifier,
        return_to: safe_return_to(query.return_to.as_deref()),
    };
    SIGNIN_TICKET.insert(&*state, &secret, &started).await?;
    let mut response = Redirect::to(&url).into_response();
    SIGNIN_TICKET.give(config, &mut response, &secret);
    Ok(response)
}

#[derive(Deserialize)]
struct Callback {
    code: String,
    state: String,
}

async fn callback<S: SignInAtServer>(
    State(state): State<Arc<S>>,
    headers: HeaderMap,
    Query(query): Query<Callback>,
) -> Response {
    // Checked before taking the ticket, which stays good for the browser that started it.
    if !SIGNIN_TICKET.is_held(&headers, &query.state) {
        return expired().into_response();
    }
    let secret = query.state.clone();
    let mut response = finish(&*state, query).await.into_response();
    // The sign-in is over whether it succeeds or not.
    SIGNIN_TICKET.clear(state.web(), &mut response, &secret);
    response
}

fn expired() -> WebError {
    WebError::bad_request(
        "This sign-in has expired, was already used, or was started in another browser. Sign in \
         again.",
    )
}

async fn finish<S: SignInAtServer>(state: &S, query: Callback) -> WebResult {
    let ticket = state
        .site()
        .take_ticket(&TokenHash::of(&query.state), SIGNIN_TICKET.kind, now())
        .await?
        .ok_or_else(expired)?;
    let started: Started = serde_json::from_str(&ticket.payload).map_err(|_| expired())?;
    let account = state
        .accounts_client()
        .exchange(query.code, started.code_verifier)
        .await?
        .ok_or_else(expired)?;
    let session = ProviderSession {
        provider: PROVIDER.into(),
        id: account.session,
    };
    start_session(
        state,
        account.id,
        account.login,
        Some(session),
        &started.return_to,
    )
    .await
}
