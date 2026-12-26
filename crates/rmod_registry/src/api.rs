//! HTTP handlers of the registry API (see [`rmod_api`] for the endpoints and bodies).

use crate::store::{PackageStore, PublishError, VersionRecord};
use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use jiff::Timestamp;
use registry_core::web::{WebConfig, WebState};
use registry_core::{
    AccountStore, ApiToken, BlobKey, BlobStore, Scope, StoreError, TokenSecret, User, UserId,
};
use rmod::{Checksum, Limits, Package};
use rmod_api::paths;
use rmod_api::{
    ErrorBody, ErrorCode, IndexVersion, ModDetails, ModIndex, Published, Success, VersionDetails,
};
use semver::Version;
use std::collections::HashMap;
use std::sync::Arc;

/// Everything the registry needs to serve requests.
#[derive(Debug)]
pub struct Registry<A, P, B> {
    pub accounts: A,
    pub packages: P,
    pub blobs: B,
    /// The sign-in and account pages: where the registry is and how people sign in.
    pub web: WebConfig,
    /// Largest archive accepted for publishing, in bytes.
    pub max_upload: usize,
    /// Limits applied when reading uploaded archives.
    pub archive_limits: Limits,
}

impl<A, P, B> Registry<A, P, B> {
    /// A registry with default limits (64 MiB uploads, expanding to at most 256 MiB), at
    /// `http://localhost:8080` with no way to sign in from a browser.
    pub fn new(accounts: A, packages: P, blobs: B) -> Self {
        Self {
            accounts,
            packages,
            blobs,
            web: WebConfig::new("http://localhost:8080", "rmod registry")
                .with_search(crate::web::SEARCH_PATH),
            max_upload: 64 * 1024 * 1024,
            archive_limits: Limits::default(),
        }
    }
}

impl<A, P, B> WebState for Registry<A, P, B>
where
    A: AccountStore + 'static,
    P: Send + Sync + 'static,
    B: Send + Sync + 'static,
{
    type Accounts = A;

    fn accounts(&self) -> &A {
        &self.accounts
    }

    fn web(&self) -> &WebConfig {
        &self.web
    }
}

type Shared<A, P, B> = State<Arc<Registry<A, P, B>>>;

/// The registry's routes: the API, the pages for browsing mods (see [`crate::web`]), and the
/// sign-in and account pages (see [`registry_core::web`]).
pub fn router<A, P, B>(registry: Arc<Registry<A, P, B>>) -> Router
where
    A: AccountStore + 'static,
    P: PackageStore + 'static,
    B: BlobStore + 'static,
{
    let max_upload = registry.max_upload;
    Router::new()
        .route(paths::INDEX_ROUTE, get(index::<A, P, B>))
        .route(
            paths::MODS_ROUTE,
            put(publish::<A, P, B>).layer(DefaultBodyLimit::max(max_upload)),
        )
        .route(paths::MOD_ROUTE, get(details::<A, P, B>))
        .route(paths::DOWNLOAD_ROUTE, get(download::<A, P, B>))
        .route(paths::YANK_ROUTE, put(yank::<A, P, B>))
        .route(paths::UNYANK_ROUTE, put(unyank::<A, P, B>))
        .route(paths::ME_ROUTE, get(me::<A, P, B>))
        .with_state(registry.clone())
        .merge(crate::web::router(registry.clone()))
        .merge(registry_core::web::router(registry))
}

async fn me<A: AccountStore, P, B>(
    State(registry): Shared<A, P, B>,
    headers: HeaderMap,
) -> ApiResult<Json<rmod_api::User>> {
    let (user, _) = authenticate(&registry.accounts, &headers).await?;
    Ok(Json(rmod_api::User { login: user.login }))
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

/// Checks that `name` can be a mod name, so that it is never used to look anything up
/// otherwise.
fn mod_name(name: &str) -> ApiResult<&str> {
    if rmod::is_valid_name(name) {
        Ok(name)
    } else {
        Err(ApiError::not_found(format!("no mod named `{name}`")))
    }
}

fn parse_version(version: &str) -> ApiResult<Version> {
    version.parse().map_err(|e| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            ErrorCode::BadRequest,
            format!("invalid version `{version}`: {e}"),
        )
    })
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

/// The account and token of the request's `Authorization: Bearer` header.
async fn authenticate<A: AccountStore>(
    accounts: &A,
    headers: &HeaderMap,
) -> ApiResult<(User, ApiToken)> {
    let unauthorized = || {
        ApiError::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::Unauthorized,
            "this needs a valid API token, sent as `Authorization: Bearer <token>`",
        )
    };
    let secret = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(TokenSecret::from_authorization)
        .ok_or_else(unauthorized)?;
    registry_core::authenticate(accounts, &secret, Timestamp::now())
        .await?
        .ok_or_else(unauthorized)
}

fn require_scope(token: &ApiToken, scope: Scope, name: &str) -> ApiResult<()> {
    if token.grant.allows(scope, name) {
        Ok(())
    } else {
        Err(ApiError::forbidden(format!(
            "this token does not allow {scope:?} on `{name}`"
        )))
    }
}

/// Checks that `user` owns `name`, which must exist.
async fn require_owner<P: PackageStore>(packages: &P, user: &User, name: &str) -> ApiResult<()> {
    let owners = packages.owners(name).await?;
    if owners.is_empty() {
        Err(ApiError::not_found(format!("no mod named `{name}`")))
    } else if owners.contains(&user.id) {
        Ok(())
    } else {
        Err(ApiError::forbidden(format!(
            "`{}` is not an owner of `{name}`",
            user.login
        )))
    }
}

async fn versions_of<P: PackageStore>(packages: &P, name: &str) -> ApiResult<Vec<VersionRecord>> {
    let versions = packages.versions(name).await?;
    if versions.is_empty() {
        Err(ApiError::not_found(format!("no mod named `{name}`")))
    } else {
        Ok(versions)
    }
}

async fn index<A, P: PackageStore, B>(
    State(registry): Shared<A, P, B>,
    Path(name): Path<String>,
) -> ApiResult<Json<ModIndex>> {
    let name = mod_name(&name)?;
    let versions = versions_of(&registry.packages, name).await?;
    Ok(Json(ModIndex {
        name: name.to_owned(),
        versions: versions
            .into_iter()
            .map(|record| IndexVersion {
                version: record.manifest.module.version,
                dependencies: record.manifest.dependencies,
                rune: record.manifest.compat.rune,
                checksum: record.checksum,
                content_hash: record.content_hash,
                yanked: record.yanked,
            })
            .collect(),
    }))
}

async fn details<A: AccountStore, P: PackageStore, B>(
    State(registry): Shared<A, P, B>,
    Path(name): Path<String>,
) -> ApiResult<Json<ModDetails>> {
    let name = mod_name(&name)?;
    let mut versions = versions_of(&registry.packages, name).await?;
    versions.reverse();
    let owners = registry.packages.owners(name).await?;

    let mut logins: HashMap<UserId, rmod_api::User> = HashMap::new();
    for id in owners
        .iter()
        .chain(versions.iter().map(|v| &v.published_by))
    {
        if !logins.contains_key(id) {
            let login = match registry.accounts.user(id).await? {
                Some(user) => user.login,
                None => "(deleted account)".to_owned(),
            };
            logins.insert(id.clone(), rmod_api::User { login });
        }
    }

    let description = versions
        .iter()
        .find(|v| !v.yanked)
        .or(versions.first())
        .and_then(|v| v.manifest.module.description.clone());
    Ok(Json(ModDetails {
        name: name.to_owned(),
        description,
        owners: owners.iter().map(|id| logins[id].clone()).collect(),
        versions: versions
            .into_iter()
            .map(|record| VersionDetails {
                published_by: logins[&record.published_by].clone(),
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

async fn publish<A: AccountStore, P: PackageStore, B: BlobStore>(
    State(registry): Shared<A, P, B>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Published>> {
    let (user, token) = authenticate(&registry.accounts, &headers).await?;
    let package = Package::from_archive(&body, registry.archive_limits).map_err(|e| match e {
        rmod::Error::TooLarge { .. } => ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            ErrorCode::TooLarge,
            e.to_string(),
        ),
        e => ApiError::invalid_package(e.to_string()),
    })?;
    let manifest = package.manifest();
    let name = &manifest.module.name;

    let owners = registry.packages.owners(name).await?;
    if owners.is_empty() {
        require_scope(&token, Scope::PublishNew, name)?;
    } else {
        require_scope(&token, Scope::PublishUpdate, name)?;
        require_owner(&registry.packages, &user, name).await?;
    }
    for dependency in manifest.dependencies.keys() {
        if registry.packages.versions(dependency).await?.is_empty() {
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
        published_by: user.id,
    };
    registry
        .packages
        .publish(record)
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
            PublishError::Store(e) => e.into(),
        })?;

    tracing::info!(name, version = %manifest.module.version, publisher = user.login, "published");
    Ok(Json(Published {
        name: name.clone(),
        version: manifest.module.version.clone(),
        checksum,
        content_hash: package.content_hash(),
    }))
}

async fn download<A, P: PackageStore, B: BlobStore>(
    State(registry): Shared<A, P, B>,
    Path((name, version)): Path<(String, String)>,
) -> ApiResult<Response> {
    let name = mod_name(&name)?;
    let version = parse_version(&version)?;
    let record = versions_of(&registry.packages, name)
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

async fn yank<A: AccountStore, P: PackageStore, B>(
    state: Shared<A, P, B>,
    headers: HeaderMap,
    path: Path<(String, String)>,
) -> ApiResult<Json<Success>> {
    set_yanked(state, headers, path, true).await
}

async fn unyank<A: AccountStore, P: PackageStore, B>(
    state: Shared<A, P, B>,
    headers: HeaderMap,
    path: Path<(String, String)>,
) -> ApiResult<Json<Success>> {
    set_yanked(state, headers, path, false).await
}

async fn set_yanked<A: AccountStore, P: PackageStore, B>(
    State(registry): Shared<A, P, B>,
    headers: HeaderMap,
    Path((name, version)): Path<(String, String)>,
    yanked: bool,
) -> ApiResult<Json<Success>> {
    let name = mod_name(&name)?;
    let version = parse_version(&version)?;
    let (user, token) = authenticate(&registry.accounts, &headers).await?;
    require_scope(&token, Scope::Yank, name)?;
    require_owner(&registry.packages, &user, name).await?;
    if !registry.packages.set_yanked(name, &version, yanked).await? {
        return Err(ApiError::not_found(format!(
            "`{name}` has no version {version}"
        )));
    }
    Ok(Json(Success::new()))
}
