//! HTTP handlers of the registry API (see [`rmod_api`] for the endpoints and bodies).

use crate::store::{PackageStore, PublishError, VersionRecord, YankError};
use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use jiff::Timestamp;
use registry_core::accounts_client::AccountsTransport;
use registry_core::web::{SignInAtServer, SignInPages, TokenPages, WebConfig, WebState};
use registry_core::{
    AccountDirectory, AccountStore, AccountsClient, ApiToken, BlobKey, BlobStore, Permission,
    RegistryKind, ReservedNames, ScopeAccess, ScopeId, ScopeMember, ScopeRole, SiteStore,
    StoreError, TokenSecret, UserId, if_available,
};
use rmod::{Checksum, Limits, Package};
use rmod_api::paths;
use rmod_api::{
    ErrorBody, ErrorCode, IndexVersion, Member, Members, ModDetails, ModIndex, NewMembers,
    Published, Role, ScopeDetails, SearchHit, SearchQuery, SearchResults, Success, VersionDetails,
};
use semver::Version;
use std::collections::HashSet;
use std::sync::Arc;

/// Largest body accepted for changing the members of a scope, in bytes: every login in it is
/// looked up.
const MAX_MEMBERS_CHANGE: usize = 16 * 1024;

/// Everything the registry needs to serve requests.
#[derive(Debug)]
pub struct Registry<A, S, P, B> {
    pub accounts: A,
    /// The tokens and sessions of this registry.
    pub site: S,
    pub packages: P,
    pub blobs: B,
    /// The sign-in and account pages: where the registry is and how people sign in.
    pub web: WebConfig,
    /// Names that no account or scope can be made with.
    pub reserved_names: ReservedNames,
    /// Largest archive accepted for publishing, in bytes.
    pub max_upload: usize,
    /// Limits applied when reading uploaded archives.
    pub archive_limits: Limits,
}

impl<A, S, P, B> Registry<A, S, P, B> {
    /// A registry with default limits (64 MiB uploads, expanding to at most 256 MiB), at
    /// `http://localhost:8080` with no way to sign in from a browser.
    pub fn new(accounts: A, site: S, packages: P, blobs: B) -> Self {
        Self {
            accounts,
            site,
            packages,
            blobs,
            web: WebConfig::new("http://localhost:8080", "rmod registry")
                .with_search(crate::web::SEARCH_PATH),
            reserved_names: ReservedNames::default(),
            max_upload: 64 * 1024 * 1024,
            archive_limits: Limits::default(),
        }
    }
}

impl<A, S, P, B> WebState for Registry<A, S, P, B>
where
    A: Send + Sync + 'static,
    S: SiteStore + 'static,
    P: Send + Sync + 'static,
    B: Send + Sync + 'static,
{
    type Site = S;

    fn site(&self) -> &S {
        &self.site
    }

    fn web(&self) -> &WebConfig {
        &self.web
    }
}

impl<A, S, P, B> TokenPages for Registry<A, S, P, B>
where
    A: Send + Sync + 'static,
    S: SiteStore + 'static,
    P: Send + Sync + 'static,
    B: Send + Sync + 'static,
{
    fn kind(&self) -> RegistryKind {
        RegistryKind::Rmod
    }
}

impl<A, S, P, B> SignInPages for Registry<A, S, P, B>
where
    A: AccountStore + 'static,
    S: SiteStore + 'static,
    P: Send + Sync + 'static,
    B: Send + Sync + 'static,
{
    type Accounts = A;

    fn accounts(&self) -> &A {
        &self.accounts
    }

    fn reserved_names(&self) -> &ReservedNames {
        &self.reserved_names
    }
}

impl<T, S, P, B> SignInAtServer for Registry<AccountsClient<T>, S, P, B>
where
    T: AccountsTransport + 'static,
    S: SiteStore + 'static,
    P: Send + Sync + 'static,
    B: Send + Sync + 'static,
{
    type Transport = T;

    fn accounts_client(&self) -> &AccountsClient<T> {
        &self.accounts
    }
}

type Shared<A, S, P, B> = State<Arc<Registry<A, S, P, B>>>;

/// The registry's routes: the API, the pages for browsing mods (see [`crate::web`]), and the
/// sign-in and account pages (see [`registry_core::web`]).
///
/// For a registry that keeps its own accounts and scopes: see [`router_with_accounts_server`].
pub fn router<A, S, P, B>(registry: Arc<Registry<A, S, P, B>>) -> Router
where
    A: AccountStore + 'static,
    S: SiteStore + 'static,
    P: PackageStore + 'static,
    B: BlobStore + 'static,
{
    let scopes = Router::new()
        .route(paths::SCOPE_ROUTE, put(create_scope::<A, S, P, B>))
        .route(
            paths::SCOPE_MEMBERS_ROUTE,
            put(add_members::<A, S, P, B>)
                .delete(remove_members::<A, S, P, B>)
                .layer(DefaultBodyLimit::max(MAX_MEMBERS_CHANGE)),
        )
        .with_state(registry.clone());
    mod_router(registry.clone())
        .merge(scopes)
        .merge(registry_core::web::router(registry))
}

/// The routes of a registry whose accounts and scopes an accounts server keeps: those of
/// [`router`], but people sign in there, and scopes are not changed here.
pub fn router_with_accounts_server<T, S, P, B>(
    registry: Arc<Registry<AccountsClient<T>, S, P, B>>,
) -> Router
where
    T: AccountsTransport + 'static,
    S: SiteStore + 'static,
    P: PackageStore + 'static,
    B: BlobStore + 'static,
{
    let elsewhere = scopes_elsewhere::<AccountsClient<T>, S, P, B>;
    let scopes = Router::new()
        .route(paths::SCOPE_ROUTE, put(elsewhere))
        .route(paths::SCOPE_MEMBERS_ROUTE, put(elsewhere).delete(elsewhere))
        .with_state(registry.clone());
    mod_router(registry.clone())
        .merge(scopes)
        .merge(registry_core::web::sign_in_at_server_router(
            registry.clone(),
        ))
        .merge(registry_core::web::token_router(registry))
}

/// The routes that need accounts and scopes only to be looked up.
fn mod_router<A, S, P, B>(registry: Arc<Registry<A, S, P, B>>) -> Router
where
    A: AccountDirectory + 'static,
    S: SiteStore + 'static,
    P: PackageStore + 'static,
    B: BlobStore + 'static,
{
    let max_upload = registry.max_upload;
    Router::new()
        .route(paths::INDEX_ROUTE, get(index::<A, S, P, B>))
        .route(
            paths::MODS_ROUTE,
            put(publish::<A, S, P, B>)
                .layer(DefaultBodyLimit::max(max_upload))
                .get(search::<A, S, P, B>),
        )
        .route(paths::MOD_ROUTE, get(details::<A, S, P, B>))
        .route(paths::DOWNLOAD_ROUTE, get(download::<A, S, P, B>))
        .route(paths::YANK_ROUTE, put(yank::<A, S, P, B>))
        .route(paths::UNYANK_ROUTE, put(unyank::<A, S, P, B>))
        .route(paths::SCOPE_ROUTE, get(scope::<A, S, P, B>))
        .route(paths::ME_ROUTE, get(me::<A, S, P, B>))
        .with_state(registry.clone())
        .merge(crate::web::router(registry))
}

/// Answers changes to scopes that an accounts server keeps.
async fn scopes_elsewhere<A, S, P, B>(State(registry): Shared<A, S, P, B>) -> ApiError {
    let server = registry.web.accounts_server.as_ref();
    let server = server.map_or("the accounts server", |server| &server.url);
    ApiError::forbidden(format!("scopes are managed at {server}, not here"))
}

async fn me<A: AccountDirectory, S: SiteStore, P, B>(
    State(registry): Shared<A, S, P, B>,
    headers: HeaderMap,
) -> ApiResult<Json<rmod_api::User>> {
    let user = authenticate(&registry.site, &headers).await?.user;
    let mut logins = registry
        .accounts
        .logins(std::slice::from_ref(&user))
        .await?;
    let login = logins.remove(&user).ok_or_else(unauthorized)?;
    Ok(Json(rmod_api::User { login }))
}

/// A failed request, answered with an [`ErrorBody`].
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    code: ErrorCode,
    message: String,
}

impl ApiError {
    fn new(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, ErrorCode::BadRequest, message)
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, ErrorCode::NotFound, message)
    }

    fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, ErrorCode::Forbidden, message)
    }

    fn invalid_package(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, ErrorCode::InvalidPackage, message)
    }

    fn internal(error: impl std::fmt::Display) -> Self {
        tracing::error!("{error}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            "the registry failed to handle the request",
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
                    "the registry cannot do this right now; try again later",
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

type ApiResult<T> = Result<T, ApiError>;

fn no_mod(name: &str) -> ApiError {
    ApiError::not_found(format!("no mod named `{name}`"))
}

/// The name of the mod whose path has the segments `scope`, with its `@`, and `name`. Checked, so
/// that nothing else is ever used to look anything up.
fn mod_name(scope: &str, name: &str) -> ApiResult<String> {
    let name = format!("{scope}/{name}");
    if rmod::is_valid_name(&name) {
        Ok(name)
    } else {
        Err(no_mod(&name))
    }
}

fn parse_version(version: &str) -> ApiResult<Version> {
    version
        .parse()
        .map_err(|e| ApiError::bad_request(format!("invalid version `{version}`: {e}")))
}

/// Where the archive with `checksum` is stored.
pub(crate) fn blob_key(checksum: &Checksum) -> BlobKey {
    let hex = checksum.to_string();
    BlobKey::new(format!(
        "rmod/{}/{hex}.{}",
        &hex[..2],
        rmod::ARCHIVE_EXTENSION
    ))
    .expect("checksums make valid blob keys")
}

fn unauthorized() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        ErrorCode::Unauthorized,
        "this needs a valid API token of this registry, sent as `Authorization: Bearer <token>`",
    )
}

/// The token of the request's `Authorization: Bearer` header.
async fn authenticate(site: &impl SiteStore, headers: &HeaderMap) -> ApiResult<ApiToken> {
    let secret = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(TokenSecret::from_authorization)
        .ok_or_else(unauthorized)?;
    registry_core::authenticate(site, RegistryKind::Rmod, &secret, Timestamp::now())
        .await?
        .ok_or_else(unauthorized)
}

fn require_permission(token: &ApiToken, permission: Permission, name: &str) -> ApiResult<()> {
    if token.grant.allows(permission, name) {
        Ok(())
    } else {
        Err(ApiError::forbidden(format!(
            "this token does not allow {permission:?} on `{name}`"
        )))
    }
}

/// A member of a scope.
struct ScopeUser {
    scope: ScopeId,
    login: String,
    role: ScopeRole,
}

/// Checks that the scope `name`, without its `@`, exists and has `user` as a member.
async fn require_member(
    accounts: &impl AccountDirectory,
    user: &UserId,
    name: &str,
) -> ApiResult<ScopeUser> {
    let access = accounts.scope_access(name, user).await?;
    let ScopeAccess { scope, login, role } = access.ok_or_else(|| no_scope(name))?;
    let login = login.ok_or_else(unauthorized)?;
    match role {
        Some(role) => Ok(ScopeUser { scope, login, role }),
        None => Err(ApiError::forbidden(format!(
            "`{login}` is not a member of the scope `@{name}`"
        ))),
    }
}

/// The mod `name` was published in a scope which is not the one of that name now.
fn other_scope(name: &str) -> ApiError {
    ApiError::forbidden(format!(
        "`{name}` was published in an earlier scope of the same name, and only its members can \
         change it"
    ))
}

fn no_scope(name: &str) -> ApiError {
    ApiError::not_found(format!("no scope named `@{name}`"))
}

async fn versions_of<P: PackageStore>(packages: &P, name: &str) -> ApiResult<Vec<VersionRecord>> {
    let versions = packages.versions(name).await?;
    if versions.is_empty() {
        Err(no_mod(name))
    } else {
        Ok(versions)
    }
}

async fn index<A, S, P: PackageStore, B>(
    State(registry): Shared<A, S, P, B>,
    Path((scope, name)): Path<(String, String)>,
) -> ApiResult<Json<ModIndex>> {
    let name = mod_name(&scope, &name)?;
    let versions = versions_of(&registry.packages, &name).await?;
    Ok(Json(ModIndex {
        name,
        versions: versions
            .into_iter()
            .map(|record| IndexVersion {
                dependencies: record.manifest.requirements(),
                version: record.manifest.module.version,
                compat: record.manifest.compat,
                checksum: record.checksum,
                content_hash: record.content_hash,
                yanked: record.yanked,
            })
            .collect(),
    }))
}

async fn search<A, S, P: PackageStore, B>(
    State(registry): Shared<A, S, P, B>,
    query: Result<Query<SearchQuery>, QueryRejection>,
) -> ApiResult<Json<SearchResults>> {
    let Query(query) = query.map_err(|e| ApiError::bad_request(e.body_text()))?;
    let found = crate::web::find(
        &registry.packages,
        query.q.as_deref().unwrap_or_default(),
        query.page.unwrap_or(1).into(),
    )
    .await?;
    Ok(Json(SearchResults {
        mods: found
            .mods
            .into_iter()
            .map(|listed| {
                let module = listed.record.manifest.module;
                SearchHit {
                    name: module.name,
                    description: module.description,
                    newest_version: module.version,
                }
            })
            .collect(),
        total: found.total,
    }))
}

/// The account with `login` as shown publicly, or one that no longer exists.
pub(crate) fn public_login(login: Option<&String>) -> String {
    login.map_or("(deleted account)", String::as_str).to_owned()
}

async fn details<A: AccountDirectory, S, P: PackageStore, B>(
    State(registry): Shared<A, S, P, B>,
    Path((scope, name)): Path<(String, String)>,
) -> ApiResult<Json<ModDetails>> {
    let name = mod_name(&scope, &name)?;
    let mut versions = versions_of(&registry.packages, &name).await?;
    versions.reverse();

    let publishers: HashSet<&UserId> = versions.iter().map(|v| &v.published_by).collect();
    let publishers: Vec<UserId> = publishers.into_iter().cloned().collect();
    let logins = if_available(registry.accounts.logins(&publishers).await)?;

    let description = versions
        .iter()
        .find(|v| !v.yanked)
        .or(versions.first())
        .and_then(|v| v.manifest.module.description.clone());
    Ok(Json(ModDetails {
        name,
        description,
        versions: versions
            .into_iter()
            .map(|record| VersionDetails {
                published_by: logins.as_ref().map(|logins| rmod_api::User {
                    login: public_login(logins.get(&record.published_by)),
                }),
                version: record.manifest.module.version,
                checksum: record.checksum,
                content_hash: record.content_hash,
                size: record.size,
                yanked: record.yanked,
                published_at: record.published_at,
            })
            .collect(),
    }))
}

async fn publish<A: AccountDirectory, S: SiteStore, P: PackageStore, B: BlobStore>(
    State(registry): Shared<A, S, P, B>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Published>> {
    let token = authenticate(&registry.site, &headers).await?;
    let package = Package::from_archive(&body, registry.archive_limits).map_err(|e| match e {
        rmod::Error::TooLarge { .. } => ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::TooLarge,
            e.to_string(),
        ),
        e => ApiError::invalid_package(e.to_string()),
    })?;
    package
        .check_config_schema(rune_manifest::CONFIG_KEYWORDS)
        .map_err(|e| ApiError::invalid_package(e.to_string()))?;
    let manifest = package.manifest();
    let name = &manifest.module.name;
    let Some(scope) = rmod::split_scope(name).0 else {
        let logins = registry.accounts.logins(std::slice::from_ref(&token.user));
        let login = logins.await?.remove(&token.user).ok_or_else(unauthorized)?;
        return Err(ApiError::invalid_package(format!(
            "mods in a registry are named in a scope, as in `@{login}/{name}`"
        )));
    };

    let publisher = require_member(&registry.accounts, &token.user, scope).await?;
    let permission = if registry.packages.versions(name).await?.is_empty() {
        Permission::PublishNew
    } else {
        Permission::PublishUpdate
    };
    require_permission(&token, permission, name)?;
    let dependencies: Vec<String> = manifest.dependencies.keys().cloned().collect();
    let published = registry.packages.versions_of(&dependencies).await?;
    for (dependency, versions) in dependencies.iter().zip(published) {
        if versions.is_empty() {
            return Err(ApiError::invalid_package(format!(
                "dependency `{dependency}` is not published in this registry"
            )));
        }
    }

    // Store the archive first: a record never points to a missing archive, and an archive
    // left by a failed publish is harmless (it is stored under its checksum).
    let checksum = Checksum::of(&body);
    registry
        .blobs
        .put(&blob_key(&checksum), body.to_vec())
        .await
        .map_err(ApiError::internal)?;
    let record = VersionRecord {
        manifest_toml: package.manifest_toml().to_owned(),
        manifest: manifest.clone(),
        checksum,
        content_hash: package.content_hash(),
        size: body.len() as u64,
        yanked: false,
        published_at: Timestamp::now(),
        published_by: token.user,
    };
    registry
        .packages
        .publish(
            record,
            package.config_schema().map(str::to_owned),
            &publisher.scope,
        )
        .await
        .map_err(|e| match e {
            PublishError::VersionExists => ApiError::new(
                StatusCode::CONFLICT,
                ErrorCode::VersionExists,
                format!(
                    "`{name}` {} is already published; versions are never replaced",
                    manifest.module.version
                ),
            ),
            PublishError::NameTaken { existing } => ApiError::new(
                StatusCode::CONFLICT,
                ErrorCode::NameTaken,
                format!("the name `{name}` is too close to the existing mod `{existing}`"),
            ),
            PublishError::OtherScope => other_scope(name),
            PublishError::Store(e) => e.into(),
        })?;

    tracing::info!(name, version = %manifest.module.version, publisher = publisher.login, "published");
    Ok(Json(Published {
        name: name.clone(),
        version: manifest.module.version.clone(),
        checksum,
        content_hash: package.content_hash(),
    }))
}

async fn download<A, S, P: PackageStore, B: BlobStore>(
    State(registry): Shared<A, S, P, B>,
    Path((scope, name, version)): Path<(String, String, String)>,
) -> ApiResult<Response> {
    let name = mod_name(&scope, &name)?;
    let version = parse_version(&version)?;
    let record = versions_of(&registry.packages, &name)
        .await?
        .into_iter()
        .find(|v| *v.version() == version)
        .ok_or_else(|| ApiError::not_found(format!("`{name}` has no version {version}")))?;
    let archive = registry
        .blobs
        .get(&blob_key(&record.checksum))
        .await
        .map_err(ApiError::internal)?
        .ok_or_else(|| {
            ApiError::internal(format!("the archive of `{name}` {version} is missing"))
        })?;
    Ok((
        [(header::CONTENT_TYPE, "application/octet-stream")],
        archive,
    )
        .into_response())
}

async fn yank<A: AccountDirectory, S: SiteStore, P: PackageStore, B>(
    state: Shared<A, S, P, B>,
    headers: HeaderMap,
    path: Path<(String, String, String)>,
) -> ApiResult<Json<Success>> {
    set_yanked(state, headers, path, true).await
}

async fn unyank<A: AccountDirectory, S: SiteStore, P: PackageStore, B>(
    state: Shared<A, S, P, B>,
    headers: HeaderMap,
    path: Path<(String, String, String)>,
) -> ApiResult<Json<Success>> {
    set_yanked(state, headers, path, false).await
}

async fn set_yanked<A: AccountDirectory, S: SiteStore, P: PackageStore, B>(
    State(registry): Shared<A, S, P, B>,
    headers: HeaderMap,
    Path((scope, name, version)): Path<(String, String, String)>,
    yanked: bool,
) -> ApiResult<Json<Success>> {
    let name = mod_name(&scope, &name)?;
    let version = parse_version(&version)?;
    let token = authenticate(&registry.site, &headers).await?;
    require_permission(&token, Permission::Yank, &name)?;
    let scope = rmod::split_scope(&name).0.unwrap_or_default();
    let member = require_member(&registry.accounts, &token.user, scope).await?;
    registry
        .packages
        .set_yanked(&name, &version, yanked, &member.scope)
        .await
        .map_err(|e| match e {
            YankError::NoVersion => {
                ApiError::not_found(format!("`{name}` has no version {version}"))
            }
            YankError::OtherScope => other_scope(&name),
            YankError::Store(e) => e.into(),
        })?;
    Ok(Json(Success::new()))
}

/// Checks that `name`, without its `@`, can be a scope, so that nothing else is ever used to look
/// one up.
fn scope_name(name: &str) -> ApiResult<&str> {
    if rmod::is_valid_scope(name) {
        Ok(name)
    } else {
        Err(no_scope(name))
    }
}

async fn scope<A: AccountDirectory, S, P, B>(
    State(registry): Shared<A, S, P, B>,
    Path(name): Path<String>,
) -> ApiResult<Json<ScopeDetails>> {
    let name = scope_name(&name)?;
    let scope = registry.accounts.scope(name).await?;
    let scope = scope.ok_or_else(|| no_scope(name))?;
    let member = |member: &ScopeMember| Member {
        login: public_login(member.login.as_ref()),
        role: match member.role {
            ScopeRole::Member => Role::Member,
            ScopeRole::Admin => Role::Admin,
        },
    };
    Ok(Json(ScopeDetails {
        members: scope.members.iter().map(member).collect(),
        name: scope.name,
    }))
}

/// The account of the request, whose token must allow managing scopes.
async fn scope_manager(site: &impl SiteStore, headers: &HeaderMap) -> ApiResult<UserId> {
    let token = authenticate(site, headers).await?;
    if token.grant.allows_managing_scopes() {
        Ok(token.user)
    } else {
        Err(ApiError::forbidden(
            "this token does not allow managing scopes",
        ))
    }
}

async fn create_scope<A: AccountStore, S: SiteStore, P, B>(
    State(registry): Shared<A, S, P, B>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> ApiResult<Json<Success>> {
    let user = scope_manager(&registry.site, &headers).await?;
    if !rmod::is_valid_scope(&name) {
        return Err(ApiError::bad_request(format!(
            "`{name}` cannot be a scope: scopes have 1 to 39 lowercase letters, digits and single \
             `-`"
        )));
    }
    let taken = |message| ApiError::new(StatusCode::CONFLICT, ErrorCode::NameTaken, message);
    if registry.reserved_names.contains(&name) {
        return Err(taken(format!("the scope `@{name}` is reserved")));
    }
    registry
        .accounts
        .create_scope(&name, &user, Timestamp::now())
        .await
        .map_err(|e| match e {
            StoreError::Conflict(message) => taken(message),
            e => e.into(),
        })?;
    tracing::info!(scope = name, by = user.0, "scope created");
    Ok(Json(Success::new()))
}

/// Checks that the request may change the members of the scope `name`. Returns who makes it.
async fn scope_admin(
    accounts: &impl AccountDirectory,
    site: &impl SiteStore,
    headers: &HeaderMap,
    name: &str,
) -> ApiResult<ScopeUser> {
    let user = scope_manager(site, headers).await?;
    let member = require_member(accounts, &user, name).await?;
    if member.role != ScopeRole::Admin {
        return Err(ApiError::forbidden(format!(
            "`{}` is not an admin of the scope `@{name}`",
            member.login
        )));
    }
    Ok(member)
}

fn parse_body<T: serde::de::DeserializeOwned>(body: &[u8]) -> ApiResult<T> {
    serde_json::from_slice(body)
        .map_err(|e| ApiError::bad_request(format!("invalid change of members: {e}")))
}

/// The accounts with `logins`, of which there must be some, and all must exist.
async fn accounts_named<A: AccountStore>(
    accounts: &A,
    logins: &[String],
) -> ApiResult<Vec<UserId>> {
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

async fn add_members<A: AccountStore, S: SiteStore, P, B>(
    State(registry): Shared<A, S, P, B>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Success>> {
    let name = scope_name(&name)?;
    let accounts = &registry.accounts;
    let user = scope_admin(accounts, &registry.site, &headers, name).await?;
    let new: NewMembers = parse_body(&body)?;
    let ids = accounts_named(accounts, &new.logins).await?;
    let role = match new.role {
        Role::Member => ScopeRole::Member,
        Role::Admin => ScopeRole::Admin,
    };
    if !accounts.add_scope_members(name, &ids, role).await? {
        return Err(no_scope(name));
    }
    tracing::info!(scope = name, by = user.login, added = ?ids, ?role, "members changed");
    Ok(Json(Success::new()))
}

async fn remove_members<A: AccountStore, S: SiteStore, P, B>(
    State(registry): Shared<A, S, P, B>,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Success>> {
    let name = scope_name(&name)?;
    let accounts = &registry.accounts;
    let user = scope_admin(accounts, &registry.site, &headers, name).await?;
    let removed: Members = parse_body(&body)?;
    let ids = accounts_named(accounts, &removed.logins).await?;
    // The scope exists, since `user` is in it: scopes are never deleted.
    if !accounts.remove_scope_members(name, &ids).await? {
        return Err(ApiError::bad_request(format!(
            "`@{name}` must keep an admin; add another before removing these"
        )));
    }
    tracing::info!(scope = name, by = user.login, removed = ?ids, "members changed");
    Ok(Json(Success::new()))
}
