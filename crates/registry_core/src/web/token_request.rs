//! Giving a token to a program on the person's machine, such as `scribe`.
//!
//! The program opens a page here with a [`TokenRequest`]. Any other program, or a link, can open it
//! too, so nothing happens until the person allows it. The browser then takes a code to the program,
//! on `127.0.0.1` only, which exchanges it for the token. PKCE keeps the code useless to anyone else
//! who sees it.

use super::{
    PERMISSIONS, SignedInUser, TokenPages, WebError, WebResult, check_csrf, now, page,
    require_user, token_kinds, token_name,
};
use crate::accounts::UserId;
use crate::api::{ApiError, ApiResult};
use crate::auth::{Grant, TokenHash, random_secret};
use crate::signin::{is_pkce_challenge, pkce_challenge, url_with_query};
use crate::site::{SiteStore, Ticket, issue_token};
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, HeaderValue, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use jiff::SignedDuration;
use maud::html;
use rmod_api::{NewToken, TokenExchange, TokenRequest, paths};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;

/// [`Ticket::kind`] of the codes.
const CODE: &str = "token_code";

/// How long a code is valid. The browser takes it straight to the program.
const CODE_LIFETIME: SignedDuration = SignedDuration::from_mins(1);

/// How long the tokens are valid, in days. Getting another takes little.
const TOKEN_DAYS: i64 = 90;

/// Longest `state` taken, in bytes: it comes back in an address.
const MAX_STATE_LEN: usize = 256;

/// What a code stands for.
#[derive(Serialize, Deserialize)]
struct Code {
    code_challenge: String,
    user: UserId,
    name: String,
    grant: Grant,
}

type Asked = Result<Query<TokenRequest>, QueryRejection>;

pub(super) fn router<S: TokenPages>(state: Arc<S>) -> Router {
    Router::new()
        .route(paths::TOKEN_REQUEST_ROUTE, get(ask::<S>).post(allow::<S>))
        .route(paths::TOKENS_ROUTE, post(exchange::<S>))
        .with_state(state)
}

/// The request in the address, and the grant of the token it asks for.
fn read_request(state: &impl TokenPages, asked: Asked) -> WebResult<(TokenRequest, Grant)> {
    let wrong = || WebError::bad_request("The program did not ask for a token the right way.");
    let Query(request) = asked.map_err(|_| wrong())?;
    let state_fits = (1..=MAX_STATE_LEN).contains(&request.state.len());
    if request.port == 0 || !state_fits || !is_pkce_challenge(&request.code_challenge) {
        return Err(wrong());
    }
    let asked: Vec<&str> = request.permissions.split_whitespace().collect();
    let permissions: BTreeSet<_> = PERMISSIONS
        .iter()
        .filter(|(_, name, _)| asked.contains(name))
        .map(|(permission, ..)| *permission)
        .collect();
    if permissions.is_empty() || permissions.len() != asked.len() {
        return Err(wrong());
    }
    let kind = token_kinds(state)
        .into_iter()
        .find(|kind| permissions.iter().all(|p| kind.permissions().contains(p)))
        .ok_or_else(|| WebError::bad_request("There are no such tokens here."))?;
    let grant = Grant {
        kind,
        permissions,
        packages: None,
    };
    Ok((request, grant))
}

/// The page with `request`, to come back to after signing in, and to send its form to.
fn address(request: &TokenRequest) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("port", &request.port.to_string())
        .append_pair("state", &request.state)
        .append_pair("code_challenge", &request.code_challenge)
        .append_pair("name", &request.name)
        .append_pair("permissions", &request.permissions);
    format!("{}?{}", paths::TOKEN_REQUEST_ROUTE, query.finish())
}

/// Where the program listens, with the answer `name` to `request`. No other host is ever used.
fn answer(request: &TokenRequest, name: &str, value: &str) -> String {
    let program = format!("http://127.0.0.1:{}/", request.port);
    url_with_query(&program, &[(name, value), ("state", &request.state)])
        .expect("the address is valid")
}

async fn signed_in<S: TokenPages>(
    state: &S,
    headers: &HeaderMap,
    request: &TokenRequest,
) -> WebResult<Result<SignedInUser, Response>> {
    require_user(state, headers, &address(request)).await
}

async fn ask<S: TokenPages>(
    State(state): State<Arc<S>>,
    headers: HeaderMap,
    asked: Asked,
) -> WebResult {
    let (request, grant) = read_request(&*state, asked)?;
    let user = match signed_in(&*state, &headers, &request).await? {
        Ok(user) => user,
        Err(redirect) => return Ok(redirect),
    };
    let config = state.web();
    let content = html! {
        h1 { "Allow a program to use your account?" }
        p {
            "A program on this computer, which calls itself " strong { (request.name) }
            ", asks for a token of the " (config.site_name) ". With it, it can do this as "
            strong { (user.login) } ":"
        }
        ul {
            @for (permission, _, label) in PERMISSIONS {
                @if grant.permissions.contains(&permission) { li { (label) } }
            }
        }
        p.notice {
            "Allow it only if you have just run a command that opened this page, such as "
            code { "scribe login" } "."
        }
        form method="post" action=(address(&request)) {
            input type="hidden" name="csrf" value=(user.csrf);
            p { label {
                "Name of the token"
                input type="text" name="name" value=(request.name) required maxlength="64";
            } }
            p.muted {
                "It works for " (TOKEN_DAYS) " days. You can revoke it before, on "
                a href="/account" { "your account page" } "."
            }
            p {
                button type="submit" { "Allow" } " "
                a.button href=(answer(&request, "error", "access_denied")) { "Do not allow" }
            }
        }
    };
    let mut response = page(config, Some(&user.login), "Allow a program", content).into_response();
    // No other site can show the page in a frame, to have its button pressed unknowingly.
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("frame-ancestors 'none'"),
    );
    Ok(response)
}

#[derive(Deserialize)]
struct AllowForm {
    csrf: String,
    name: String,
}

async fn allow<S: TokenPages>(
    State(state): State<Arc<S>>,
    headers: HeaderMap,
    asked: Asked,
    Form(form): Form<AllowForm>,
) -> WebResult {
    let (request, grant) = read_request(&*state, asked)?;
    let user = match signed_in(&*state, &headers, &request).await? {
        Ok(user) => user,
        Err(redirect) => return Ok(redirect),
    };
    check_csrf(&user, &form.csrf)?;
    let code = random_secret();
    let payload = Code {
        code_challenge: request.code_challenge.clone(),
        user: user.id,
        name: token_name(&form.name)?.to_owned(),
        grant,
    };
    let ticket = Ticket {
        hash: TokenHash::of(&code),
        kind: CODE.into(),
        payload: serde_json::to_string(&payload).expect("the ticket serializes"),
        expires_at: now() + CODE_LIFETIME,
    };
    state.site().insert_ticket(ticket).await?;
    Ok(Redirect::to(&answer(&request, "code", &code)).into_response())
}

async fn exchange<S: TokenPages>(
    State(state): State<Arc<S>>,
    body: Result<Json<TokenExchange>, JsonRejection>,
) -> ApiResult<Response> {
    let Json(exchange) = body.map_err(|e| ApiError::bad_request(e.body_text()))?;
    // Taken, so that it works once, even for those who may not have it.
    let ticket = TokenHash::of(&exchange.code);
    let ticket = state.site().take_ticket(&ticket, CODE, now()).await?;
    let code = ticket
        .and_then(|ticket| serde_json::from_str::<Code>(&ticket.payload).ok())
        .filter(|code| code.code_challenge == pkce_challenge(&exchange.code_verifier))
        .ok_or_else(|| {
            ApiError::bad_request("the code is not valid: it works once, for a minute")
        })?;
    let made = now();
    let expires = made + SignedDuration::from_hours(TOKEN_DAYS * 24);
    let (token, secret) = issue_token(
        state.site(),
        &code.user,
        code.name,
        code.grant,
        made,
        Some(expires),
    )
    .await?;
    tracing::info!(
        user = token.user.0,
        token = token.id.0,
        "token given to a program"
    );
    let body = NewToken {
        token: secret.as_str().to_owned(),
    };
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response())
}
