//! What the HTTP APIs of the servers share: errors, checking tokens, and scopes.
//!
//! Requests and answers about scopes are those of [`rmod_api`], for every server that keeps scopes.

use crate::StoreError;
use crate::accounts::{AccountDirectory, AccountStore, UserId};
use crate::auth::{Permission, TokenKind, TokenSecret};
use crate::scopes::{ReservedNames, ScopeAccess, ScopeId, ScopeMember, ScopeRole, is_valid_name};
use crate::site::{ApiToken, SiteStore};
use axum::Json;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use jiff::Timestamp;
use rmod_api::{ErrorBody, ErrorCode, Member, Role, ScopeDetails, User};

/// A failed request, answered with an [`ErrorBody`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: ErrorCode,
    pub message: String,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, ErrorCode::BadRequest, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, ErrorCode::NotFound, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, ErrorCode::Forbidden, message)
    }

    /// No valid token of `kind` was sent.
    pub fn unauthorized(kind: TokenKind) -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::Unauthorized,
            format!(
                "this needs a valid API token of this server that starts with `{kind}_`, sent as \
                 `Authorization: Bearer <token>`"
            ),
        )
    }

    /// Logs `error`, and says no more than that something failed.
    pub fn internal(error: impl std::fmt::Display) -> Self {
        tracing::error!("{error}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            "the server failed to handle the request",
        )
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Conflict(message) => {
                Self::new(StatusCode::CONFLICT, ErrorCode::Other, message)
            }
            StoreError::Unavailable(_) => {
                tracing::warn!("{error}");
                Self::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    ErrorCode::Unavailable,
                    "the server cannot do this right now; try again later",
                )
            }
            StoreError::Backend(_) => Self::internal(error),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorBody {
            code: self.code,
            message: self.message,
        };
        (self.status, Json(body)).into_response()
    }
}

/// The token of the request's `Authorization: Bearer` header, which must be of `kind`.
pub async fn authenticate(
    site: &impl SiteStore,
    kind: TokenKind,
    headers: &HeaderMap,
) -> ApiResult<ApiToken> {
    let unauthorized = || ApiError::unauthorized(kind);
    let secret = bearer(headers).ok_or_else(unauthorized)?;
    crate::site::authenticate(site, kind, &secret, Timestamp::now())
        .await?
        .ok_or_else(unauthorized)
}

fn bearer(headers: &HeaderMap) -> Option<TokenSecret> {
    let header = headers.get(header::AUTHORIZATION)?;
    TokenSecret::from_authorization(header.to_str().ok()?)
}

/// The account that the request's token belongs to, if it is of one of `kinds`.
pub async fn me(
    accounts: &impl AccountDirectory,
    site: &impl SiteStore,
    kinds: &[TokenKind],
    headers: &HeaderMap,
) -> ApiResult<Json<User>> {
    let sent = bearer(headers).map(|secret| secret.kind());
    let kind = sent.filter(|kind| kinds.contains(kind));
    let kind = kind.unwrap_or(kinds[0]);
    let user = authenticate(site, kind, headers).await?.user;
    let mut logins = accounts.logins(std::slice::from_ref(&user)).await?;
    let login = logins.remove(&user);
    let login = login.ok_or_else(|| ApiError::unauthorized(kind))?;
    Ok(Json(User { login }))
}

/// A member of a scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeUser {
    pub scope: ScopeId,
    pub login: String,
    pub role: ScopeRole,
}

/// Checks that the scope `name`, without its `@`, exists and has `user` as a member.
pub async fn require_member(
    accounts: &impl AccountDirectory,
    user: &UserId,
    name: &str,
) -> ApiResult<ScopeUser> {
    let access = accounts.scope_access(name, user).await?;
    let ScopeAccess { scope, login, role } = access.ok_or_else(|| no_scope(name))?;
    let login = login.ok_or_else(|| ApiError::forbidden("your account no longer exists"))?;
    match role {
        Some(role) => Ok(ScopeUser { scope, login, role }),
        None => Err(ApiError::forbidden(format!(
            "`{login}` is not a member of the scope `@{name}`"
        ))),
    }
}

fn no_scope(name: &str) -> ApiError {
    ApiError::not_found(format!("no scope named `@{name}`"))
}

/// Checks that `name`, without its `@`, can be a scope, so that nothing else is ever used to look
/// one up.
fn scope_name(name: &str) -> ApiResult<&str> {
    if is_valid_name(name) {
        Ok(name)
    } else {
        Err(no_scope(name))
    }
}

/// The login of an account as shown publicly, which may no longer exist.
pub fn public_login(login: Option<&String>) -> String {
    login.map_or("(deleted account)", String::as_str).to_owned()
}

/// The scope `name` as anyone may see it.
pub async fn scope_details(
    accounts: &impl AccountDirectory,
    name: &str,
) -> ApiResult<ScopeDetails> {
    let name = scope_name(name)?;
    let scope = accounts.scope(name).await?.ok_or_else(|| no_scope(name))?;
    let member = |member: &ScopeMember| Member {
        login: public_login(member.login.as_ref()),
        role: match member.role {
            ScopeRole::Member => Role::Member,
            ScopeRole::Admin => Role::Admin,
        },
    };
    Ok(ScopeDetails {
        members: scope.members.iter().map(member).collect(),
        name: scope.name,
    })
}

/// The account of the request, whose token must allow managing scopes.
pub(crate) async fn scope_manager(site: &impl SiteStore, headers: &HeaderMap) -> ApiResult<UserId> {
    let token = authenticate(site, TokenKind::Account, headers).await?;
    if token.grant.permissions.contains(&Permission::ManageScopes) {
        Ok(token.user)
    } else {
        Err(ApiError::forbidden(
            "this token does not allow managing scopes",
        ))
    }
}

/// Makes the scope `name`, with `user` as its admin.
pub(crate) async fn create_scope(
    accounts: &impl AccountStore,
    reserved: &ReservedNames,
    user: &UserId,
    name: &str,
) -> ApiResult<()> {
    if !is_valid_name(name) {
        return Err(ApiError::bad_request(format!(
            "`{name}` cannot be a scope: scopes have 1 to 39 lowercase letters, digits and single \
             `-`"
        )));
    }
    let taken = |message| ApiError::new(StatusCode::CONFLICT, ErrorCode::NameTaken, message);
    if reserved.contains(name) {
        return Err(taken(format!("the scope `@{name}` is reserved")));
    }
    let created = accounts.create_scope(name, user, Timestamp::now()).await;
    created.map_err(|e| match e {
        StoreError::Conflict(message) => taken(message),
        e => e.into(),
    })?;
    tracing::info!(scope = name, by = user.0, "scope created");
    Ok(())
}

/// Checks that `user` may change the members of the scope `name`. Returns their login.
async fn require_admin(
    accounts: &impl AccountDirectory,
    user: &UserId,
    name: &str,
) -> ApiResult<String> {
    let member = require_member(accounts, user, scope_name(name)?).await?;
    match member.role {
        ScopeRole::Admin => Ok(member.login),
        ScopeRole::Member => Err(ApiError::forbidden(format!(
            "`{}` is not an admin of the scope `@{name}`",
            member.login
        ))),
    }
}

/// The accounts with `logins`, of which there must be some, and all must exist.
async fn accounts_named(accounts: &impl AccountStore, logins: &[String]) -> ApiResult<Vec<UserId>> {
    if logins.is_empty() {
        return Err(ApiError::bad_request("the change of members names no one"));
    }
    let mut ids = Vec::with_capacity(logins.len());
    for login in logins {
        let account = accounts.user_by_login(login).await?;
        let account = account
            .ok_or_else(|| ApiError::bad_request(format!("no account with the login `{login}`")))?;
        ids.push(account.id);
    }
    Ok(ids)
}

/// Adds the accounts with `logins` to the scope `name`, as `user` asks.
pub(crate) async fn add_members(
    accounts: &impl AccountStore,
    user: &UserId,
    name: &str,
    logins: &[String],
    role: Role,
) -> ApiResult<()> {
    let by = require_admin(accounts, user, name).await?;
    let ids = accounts_named(accounts, logins).await?;
    let role = match role {
        Role::Member => ScopeRole::Member,
        Role::Admin => ScopeRole::Admin,
    };
    if !accounts.add_scope_members(name, &ids, role).await? {
        return Err(no_scope(name));
    }
    tracing::info!(scope = name, by, added = ?ids, ?role, "members changed");
    Ok(())
}

/// Removes the accounts with `logins` from the scope `name`, as `user` asks.
pub(crate) async fn remove_members(
    accounts: &impl AccountStore,
    user: &UserId,
    name: &str,
    logins: &[String],
) -> ApiResult<()> {
    let by = require_admin(accounts, user, name).await?;
    let ids = accounts_named(accounts, logins).await?;
    // The scope exists, since `user` is in it: scopes are never deleted.
    if !accounts.remove_scope_members(name, &ids).await? {
        return Err(ApiError::bad_request(format!(
            "`@{name}` must keep an admin; add another before removing these"
        )));
    }
    tracing::info!(scope = name, by, removed = ?ids, "members changed");
    Ok(())
}
