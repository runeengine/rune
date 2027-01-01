//! HTTP handlers of the registry API (see [`rmod_api`] for the endpoints and bodies).

use crate::store::{PackageStore, PublishError, Schemas, VersionRecord, YankError};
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
use registry_core::api::{ApiError, ApiResult, public_login, require_member, scope_details};
use registry_core::web::{SignInAtServer, SignInPages, TokenPages, WebConfig, WebState};
use registry_core::{
    AccountDirectory, AccountStore, AccountsClient, ApiToken, BlobKey, BlobStore, Permission,
    ReservedNames, SiteStore, TokenKind, UserId, if_available,
};
use rmod::{Checksum, Limits, Package};
use rmod_api::paths;
use rmod_api::{
    ErrorCode, IndexVersion, ModDetails, ModIndex, Published, RegistryInfo, ScopeDetails,
    SearchHit, SearchQuery, SearchResults, Success, VersionDetails,
};
use semver::Version;
use std::collections::HashSet;
use std::sync::Arc;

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
    fn kind(&self) -> TokenKind {
        TokenKind::Rmod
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

/// The registry's routes: the API, the pages for browsing mods (see [`crate::web`]), and those to
/// sign in and to manage tokens and scopes (see [`registry_core::web`]).
///
/// For a registry that keeps its own accounts and scopes: see [`router_with_accounts_server`].
pub fn router<A, S, P, B>(registry: Arc<Registry<A, S, P, B>>) -> Router
where
    A: AccountStore + 'static,
    S: SiteStore + 'static,
    P: PackageStore + 'static,
    B: BlobStore + 'static,
{
    mod_router(registry.clone()).merge(registry_core::web::router(registry))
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
        .route(
            paths::SCOPE_ROUTE,
            get(scope::<AccountsClient<T>, S, P, B>).put(elsewhere),
        )
        .route(paths::SCOPE_MEMBERS_ROUTE, put(elsewhere).delete(elsewhere))
        .route(paths::ME_ROUTE, get(me::<AccountsClient<T>, S, P, B>))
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
        .route(paths::INFO_ROUTE, get(info::<A, S, P, B>))
        .with_state(registry.clone())
        .merge(crate::web::router(registry))
}

/// Answers changes to scopes that an accounts server keeps.
async fn scopes_elsewhere<A, S, P, B>(State(registry): Shared<A, S, P, B>) -> ApiError {
    let server = registry.web.accounts_server.as_ref();
    let server = server.map_or("the accounts server", |server| &server.url);
    ApiError::forbidden(format!("scopes are managed at {server}, not here"))
}

async fn info<A, S, P, B>(State(registry): Shared<A, S, P, B>) -> Json<RegistryInfo> {
    let server = registry.web.accounts_server.as_ref();
    Json(RegistryInfo {
        accounts_server: server.map(|server| server.url.clone()),
    })
}

async fn me<A: AccountDirectory, S: SiteStore, P, B>(
    State(registry): Shared<A, S, P, B>,
    headers: HeaderMap,
) -> ApiResult<Json<rmod_api::User>> {
    registry_core::api::me(
        &registry.accounts,
        &registry.site,
        &[TokenKind::Rmod],
        &headers,
    )
    .await
}

async fn scope<A: AccountDirectory, S, P, B>(
    State(registry): Shared<A, S, P, B>,
    Path(name): Path<String>,
) -> ApiResult<Json<ScopeDetails>> {
    scope_details(&registry.accounts, &name).await.map(Json)
}

fn invalid_package(message: impl Into<String>) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, ErrorCode::InvalidPackage, message)
}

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

/// The token of the request.
async fn authenticate(site: &impl SiteStore, headers: &HeaderMap) -> ApiResult<ApiToken> {
    registry_core::api::authenticate(site, TokenKind::Rmod, headers).await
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

/// The mod `name` was published in a scope which is not the one of that name now.
fn other_scope(name: &str) -> ApiError {
    ApiError::forbidden(format!(
        "`{name}` was published in an earlier scope of the same name, and only its members can \
         change it"
    ))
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
        e => invalid_package(e.to_string()),
    })?;
    package
        .check_schemas(rune_manifest::CONFIG_KEYWORDS)
        .map_err(|e| invalid_package(e.to_string()))?;
    let manifest = package.manifest();
    rune_manifest::check_runtime_table(&manifest.runtime).map_err(invalid_package)?;
    let name = &manifest.module.name;
    let Some(scope) = rmod::split_scope(name).0 else {
        let logins = registry.accounts.logins(std::slice::from_ref(&token.user));
        let login = logins
            .await?
            .remove(&token.user)
            .ok_or_else(|| ApiError::unauthorized(TokenKind::Rmod))?;
        return Err(invalid_package(format!(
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
            return Err(invalid_package(format!(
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
        .publish(record, Schemas::of(&package), &publisher.scope)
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
