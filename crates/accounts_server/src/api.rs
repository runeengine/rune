//! What sites ask, server to server (see [`accounts_api`]). It changes no account or scope.

use crate::pages::{CODE, Code, SIGN_OUT, SignOutTicket};
use crate::{AccountsServer, Site};
use accounts_api::{
    Access, AccessAnswer, AccessQuery, CodeExchange, ErrorBody, Logins, LoginsQuery, Member, Role,
    ScopeAnswer, SignIn, SignInAnswer,
};
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::Timestamp;
use registry_core::{
    AccountStore, ScopeRole, SiteStore, StoreError, Ticket, TokenHash, UserId, random_secret,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

type Shared<A, S> = State<Arc<AccountsServer<A, S>>>;

pub(crate) fn router<A: AccountStore + 'static, S: SiteStore + 'static>(
    server: Arc<AccountsServer<A, S>>,
) -> Router {
    Router::new()
        .route(accounts_api::LOGINS, post(logins::<A, S>))
        .route(accounts_api::SCOPE_ROUTE, get(scope::<A, S>))
        .route(accounts_api::SCOPE_ACCESS_ROUTE, get(scope_access::<A, S>))
        .route(accounts_api::SIGN_INS, post(exchange::<A, S>))
        .with_state(server)
}

/// A failed request, answered with an [`ErrorBody`].
struct ApiError(StatusCode, String);

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        tracing::error!("{error}");
        let message = "the accounts server failed to handle the request";
        Self(StatusCode::INTERNAL_SERVER_ERROR, message.into())
    }
}

impl From<JsonRejection> for ApiError {
    fn from(error: JsonRejection) -> Self {
        Self(error.status(), error.body_text())
    }
}

impl From<QueryRejection> for ApiError {
    fn from(error: QueryRejection) -> Self {
        Self(error.status(), error.body_text())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorBody { message: self.1 })).into_response()
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

/// The site whose key the request has.
fn asking<'a, A, S>(
    server: &'a AccountsServer<A, S>,
    headers: &HeaderMap,
) -> Result<&'a Site, ApiError> {
    let key = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    key.and_then(|key| server.sites.with_key(key))
        .ok_or_else(|| {
            let message = "this needs the key of a site, as `Authorization: Bearer <key>`";
            ApiError(StatusCode::UNAUTHORIZED, message.into())
        })
}

fn role(role: ScopeRole) -> Role {
    match role {
        ScopeRole::Member => Role::Member,
        ScopeRole::Admin => Role::Admin,
    }
}

async fn logins<A: AccountStore, S>(
    State(server): Shared<A, S>,
    headers: HeaderMap,
    body: Result<Json<LoginsQuery>, JsonRejection>,
) -> ApiResult<Logins> {
    asking(&server, &headers)?;
    let ids: Vec<UserId> = body?.0.ids.into_iter().map(UserId).collect();
    let logins = server.accounts.logins(&ids).await?;
    Ok(Json(Logins {
        logins: logins
            .into_iter()
            .map(|(id, login)| (id.0, login))
            .collect(),
    }))
}

async fn scope<A: AccountStore, S>(
    State(server): Shared<A, S>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> ApiResult<ScopeAnswer> {
    asking(&server, &headers)?;
    let scope = server.accounts.scope(&name).await?;
    Ok(Json(ScopeAnswer {
        scope: scope.map(|scope| accounts_api::Scope {
            id: scope.id.0,
            name: scope.name,
            members: scope
                .members
                .into_iter()
                .map(|member| Member {
                    user: member.user.0,
                    login: member.login,
                    role: role(member.role),
                })
                .collect(),
        }),
    }))
}

async fn scope_access<A: AccountStore, S>(
    State(server): Shared<A, S>,
    headers: HeaderMap,
    Path(name): Path<String>,
    query: Result<Query<AccessQuery>, QueryRejection>,
) -> ApiResult<AccessAnswer> {
    asking(&server, &headers)?;
    let user = UserId(query?.0.user);
    let access = server.accounts.scope_access(&name, &user).await?;
    Ok(Json(AccessAnswer {
        access: access.map(|access| Access {
            scope: access.scope.0,
            login: access.login,
            role: access.role.map(role),
        }),
    }))
}

async fn exchange<A, S: SiteStore>(
    State(server): Shared<A, S>,
    headers: HeaderMap,
    body: Result<Json<CodeExchange>, JsonRejection>,
) -> ApiResult<SignInAnswer> {
    let site = asking(&server, &headers)?;
    let Json(exchange) = body?;
    // Taken, so that it works once, even for those who may not have it.
    let ticket = TokenHash::of(&exchange.code);
    let ticket = server
        .site
        .take_ticket(&ticket, CODE, Timestamp::now())
        .await?;
    let code = ticket.and_then(|ticket| serde_json::from_str::<Code>(&ticket.payload).ok());
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(exchange.code_verifier.as_bytes()));
    let Some(code) = code.filter(|code| code.site == site.name && code.code_challenge == challenge)
    else {
        return Ok(Json(SignInAnswer { sign_in: None }));
    };

    let session = random_secret();
    let sign_out = SignOutTicket {
        site: code.site,
        session: code.session,
    };
    let ticket = Ticket {
        hash: TokenHash::of(&session),
        kind: SIGN_OUT.into(),
        payload: serde_json::to_string(&sign_out).expect("the ticket serializes"),
        expires_at: code.session_expires_at,
    };
    server.site.insert_ticket(ticket).await?;
    tracing::info!(site = site.name, user = code.user, "signed in");
    Ok(Json(SignInAnswer {
        sign_in: Some(SignIn {
            user: code.user,
            login: code.login,
            session,
        }),
    }))
}
