//! Managing scopes where they are kept: the API that `scribe` uses, and pages for browsers.
//!
//! | Route | |
//! |---|---|
//! | `GET`, `PUT /api/v1/scopes/{scope}` | the scope, and creating it |
//! | `PUT`, `DELETE /api/v1/scopes/{scope}/members` | adding and removing members |
//! | `GET /api/v1/me` | the account of a token |
//! | `GET`, `POST /scopes` | the account's scopes, and creating one |
//! | `GET /scopes/{scope}` | the scope and its members |
//! | `POST /scopes/{scope}/members`, `/scopes/{scope}/members/remove` | adding and removing one |
//!
//! Changes through the API need a token of [`TokenKind::Account`].

use super::{
    SignInPages, SignedInUser, TokenPages, WebError, WebResult, check_csrf, page, require_user,
    token_kinds,
};
use crate::accounts::{AccountDirectory, AccountStore};
use crate::api::{self, ApiError, ApiResult};
use crate::scopes::{ScopeRole, is_valid_name};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Form, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use maud::html;
use rmod_api::{Members, NewMembers, Role, ScopeDetails, Success, User, paths};
use serde::Deserialize;
use std::sync::Arc;

#[cfg(doc)]
use crate::auth::TokenKind;

/// Largest body accepted for changing the members of a scope, in bytes: every login in it is
/// looked up.
const MAX_MEMBERS_CHANGE: usize = 16 * 1024;

/// The routes to see and manage scopes, of a server that keeps them.
pub fn scope_router<S: SignInPages + TokenPages>(state: Arc<S>) -> Router {
    Router::new()
        .route(paths::SCOPE_ROUTE, get(details::<S>).put(create::<S>))
        .route(
            paths::SCOPE_MEMBERS_ROUTE,
            put(add::<S>)
                .delete(remove::<S>)
                .layer(DefaultBodyLimit::max(MAX_MEMBERS_CHANGE)),
        )
        .route(paths::ME_ROUTE, get(me::<S>))
        .route("/scopes", get(scopes_page::<S>).post(create_form::<S>))
        .route("/scopes/{scope}", get(scope_page::<S>))
        .route("/scopes/{scope}/members", post(add_form::<S>))
        .route("/scopes/{scope}/members/remove", post(remove_form::<S>))
        .with_state(state)
}

async fn me<S: SignInPages + TokenPages>(
    State(state): State<Arc<S>>,
    headers: HeaderMap,
) -> ApiResult<Json<User>> {
    api::me(
        state.accounts(),
        state.site(),
        &token_kinds(&*state),
        &headers,
    )
    .await
}

async fn details<S: SignInPages>(
    State(state): State<Arc<S>>,
    Path(name): Path<String>,
) -> ApiResult<Json<ScopeDetails>> {
    api::scope_details(state.accounts(), &name).await.map(Json)
}

async fn create<S: SignInPages>(
    State(state): State<Arc<S>>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Success>> {
    let user = api::scope_manager(state.site(), &headers).await?;
    api::create_scope(state.accounts(), state.reserved_names(), &user, &name).await?;
    Ok(Json(Success::new()))
}

fn parse_body<T: serde::de::DeserializeOwned>(body: &[u8]) -> ApiResult<T> {
    serde_json::from_slice(body)
        .map_err(|e| ApiError::bad_request(format!("invalid change of members: {e}")))
}

async fn add<S: SignInPages>(
    State(state): State<Arc<S>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Success>> {
    let user = api::scope_manager(state.site(), &headers).await?;
    let new: NewMembers = parse_body(&body)?;
    api::add_members(state.accounts(), &user, &name, &new.logins, new.role).await?;
    Ok(Json(Success::new()))
}

async fn remove<S: SignInPages>(
    State(state): State<Arc<S>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Success>> {
    let user = api::scope_manager(state.site(), &headers).await?;
    let removed: Members = parse_body(&body)?;
    api::remove_members(state.accounts(), &user, &name, &removed.logins).await?;
    Ok(Json(Success::new()))
}

impl From<ApiError> for WebError {
    fn from(error: ApiError) -> Self {
        Self::new(error.status, error.message)
    }
}

/// The page of the account's scopes. `failed` is why one could not be made, and its name.
async fn render_scopes<S: SignInPages>(
    state: &S,
    user: &SignedInUser,
    failed: Option<(ApiError, &str)>,
) -> WebResult {
    let config = state.web();
    let scopes = state.accounts().scopes_of(&user.id).await?;
    let (name, status) = match &failed {
        Some((error, name)) => (*name, error.status),
        None => ("", StatusCode::OK),
    };
    let content = html! {
        h1 { "Scopes" }
        p { "Packages are named in a scope, as " code { "@" (user.login) "/physics" }
            ". The members of a scope publish and yank its packages." }
        @if scopes.is_empty() {
            p.muted { "You are not in a scope." }
        } @else {
            ul {
                @for (scope, role) in &scopes {
                    li {
                        a href=(format!("/scopes/{scope}")) { "@" (scope) }
                        @if *role == ScopeRole::Admin { " " span.tag { "admin" } }
                    }
                }
            }
        }
        h2 { "Create a scope" }
        @if let Some((error, _)) = &failed { p.notice { (error.message) } }
        form method="post" action="/scopes" {
            input type="hidden" name="csrf" value=(user.csrf);
            p {
                input type="text" name="name" value=(name) placeholder="Name, without its @"
                    required maxlength="40" autocomplete="off" autocapitalize="none";
            }
            p.muted { "It cannot be renamed or deleted later." }
            p { button type="submit" { "Create scope" } }
        }
    };
    let content = page(config, Some(&user.login), "Scopes", content);
    Ok((status, content).into_response())
}

async fn scopes_page<S: SignInPages>(State(state): State<Arc<S>>, headers: HeaderMap) -> WebResult {
    match require_user(&*state, &headers, "/scopes").await? {
        Ok(user) => render_scopes(&*state, &user, None).await,
        Err(redirect) => Ok(redirect),
    }
}

#[derive(Deserialize)]
struct CreateForm {
    csrf: String,
    name: String,
}

async fn create_form<S: SignInPages>(
    State(state): State<Arc<S>>,
    headers: HeaderMap,
    Form(form): Form<CreateForm>,
) -> WebResult {
    let user = match require_user(&*state, &headers, "/scopes").await? {
        Ok(user) => user,
        Err(redirect) => return Ok(redirect),
    };
    check_csrf(&user, &form.csrf)?;
    let name = form.name.trim();
    let name = name.strip_prefix('@').unwrap_or(name);
    let created = api::create_scope(state.accounts(), state.reserved_names(), &user.id, name);
    match created.await {
        Ok(()) => Ok(Redirect::to(&format!("/scopes/{name}")).into_response()),
        Err(error) => render_scopes(&*state, &user, Some((error, name))).await,
    }
}

/// The page of the scope `name`. `failed` is why its members could not be changed.
async fn render_scope<S: SignInPages>(
    state: &S,
    user: &SignedInUser,
    name: &str,
    failed: Option<ApiError>,
) -> WebResult {
    let config = state.web();
    let scope = match is_valid_name(name) {
        true => state.accounts().scope(name).await?,
        false => None,
    };
    let scope = scope.ok_or_else(|| WebError::not_found("There is no such scope."))?;
    let admin = scope.role(&user.id) == Some(ScopeRole::Admin);
    let path = format!("/scopes/{name}/members");
    let csrf = html! { input type="hidden" name="csrf" value=(user.csrf); };
    let status = failed.as_ref().map_or(StatusCode::OK, |e| e.status);
    let content = html! {
        h1 { "@" (name) }
        p { a href="/scopes" { "Your scopes" } }
        @if let Some(error) = &failed { p.notice { (error.message) } }
        h2 { "Members" }
        table {
            tr { th { "Login" } th { "Role" } th {} }
            @for member in &scope.members {
                tr {
                    td { (api::public_login(member.login.as_ref())) }
                    td { @match member.role {
                        ScopeRole::Admin => "admin",
                        ScopeRole::Member => "member",
                    } }
                    td {
                        @if let (true, Some(login)) = (admin, &member.login) {
                            @if member.role == ScopeRole::Member {
                                form method="post" action=(path) {
                                    (csrf)
                                    input type="hidden" name="login" value=(login);
                                    input type="hidden" name="admin" value="on";
                                    button type="submit" { "Make admin" }
                                }
                            }
                            form method="post" action=(format!("{path}/remove")) {
                                (csrf)
                                input type="hidden" name="login" value=(login);
                                button type="submit" { "Remove" }
                            }
                        }
                    }
                }
            }
        }
        @if admin {
            h2 { "Add a member" }
            form method="post" action=(path) {
                (csrf)
                p {
                    input type="text" name="login" placeholder="Login" required maxlength="39"
                        autocomplete="off" autocapitalize="none";
                }
                p { label {
                    input type="checkbox" name="admin" value="on";
                    " Admin, who also adds and removes members"
                } }
                p { button type="submit" { "Add member" } }
            }
        } @else {
            p.muted { "Admins of the scope add and remove its members." }
        }
    };
    let content = page(config, Some(&user.login), &format!("@{name}"), content);
    Ok((status, content).into_response())
}

async fn scope_page<S: SignInPages>(
    State(state): State<Arc<S>>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> WebResult {
    match require_user(&*state, &headers, &here(&name)).await? {
        Ok(user) => render_scope(&*state, &user, &name, None).await,
        Err(redirect) => Ok(redirect),
    }
}

/// Path of the page of the scope `name`, or of the account's scopes if there can be no such scope.
fn here(name: &str) -> String {
    match is_valid_name(name) {
        true => format!("/scopes/{name}"),
        false => "/scopes".to_owned(),
    }
}

#[derive(Deserialize)]
struct MemberForm {
    csrf: String,
    login: String,
    admin: Option<String>,
}

async fn add_form<S: SignInPages>(
    state: State<Arc<S>>,
    path: Path<String>,
    headers: HeaderMap,
    form: Form<MemberForm>,
) -> WebResult {
    change_form(state, path, headers, form, true).await
}

async fn remove_form<S: SignInPages>(
    state: State<Arc<S>>,
    path: Path<String>,
    headers: HeaderMap,
    form: Form<MemberForm>,
) -> WebResult {
    change_form(state, path, headers, form, false).await
}

async fn change_form<S: SignInPages>(
    State(state): State<Arc<S>>,
    Path(name): Path<String>,
    headers: HeaderMap,
    Form(form): Form<MemberForm>,
    add: bool,
) -> WebResult<Response> {
    let user = match require_user(&*state, &headers, &here(&name)).await? {
        Ok(user) => user,
        Err(redirect) => return Ok(redirect),
    };
    check_csrf(&user, &form.csrf)?;
    let accounts = state.accounts();
    let logins = [form.login.trim().to_owned()];
    let changed = if add {
        let role = match form.admin {
            Some(_) => Role::Admin,
            None => Role::Member,
        };
        api::add_members(accounts, &user.id, &name, &logins, role).await
    } else {
        api::remove_members(accounts, &user.id, &name, &logins).await
    };
    match changed {
        Ok(()) => Ok(Redirect::to(&here(&name)).into_response()),
        Err(error) => render_scope(&*state, &user, &name, Some(error)).await,
    }
}
