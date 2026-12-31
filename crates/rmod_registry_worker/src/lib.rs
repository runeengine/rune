//! The rmod registry on Cloudflare Workers: the same routes as the `rmod_registry` server, with
//! the database on a SurrealDB server and archives in R2.
#![cfg(target_family = "wasm")]

mod blobs;
mod log;

use axum::http::StatusCode;
use axum::response::IntoResponse;
use blobs::R2BlobStore;
use registry_core::ReservedNames;
use registry_core::signin::WorkOsProvider;
use registry_core::surreal::{
    Credentials, Database, HttpDatabase, SurrealAccountStore, SurrealSiteStore,
};
use registry_core::web::WebConfig;
use rmod_registry::{Registry, SurrealPackageStore, router};
use std::sync::{Arc, OnceLock};
use tower::ServiceExt;
use worker::{Context, Env, Error, HttpRequest, Result, event};

/// Largest archive accepted, in bytes, and what it may expand to. A Worker has 128 MiB of memory
/// for the requests it answers at the same time, and publishing holds both in it.
const MAX_UPLOAD: usize = 16 * 1024 * 1024;
const MAX_UNPACKED: u64 = 32 * 1024 * 1024;

/// Shared by the requests this instance of the Worker answers. It holds no connection, which a
/// request could not use after the one that opened it, but the token that the database gave.
static DATABASE: OnceLock<Database> = OnceLock::new();

#[event(start)]
fn start() {
    log::start();
}

#[event(fetch)]
async fn fetch(
    request: HttpRequest,
    env: Env,
    _context: Context,
) -> Result<axum::http::Response<axum::body::Body>> {
    let registry = match registry(&env) {
        Ok(registry) => registry,
        Err(error) => {
            // Not for the client, whom the settings do not concern.
            tracing::error!("{error}");
            let message = "The registry is unavailable. Try again later.";
            return Ok((StatusCode::SERVICE_UNAVAILABLE, message).into_response());
        }
    };
    let Ok(response) = router(Arc::new(registry)).oneshot(request).await;
    Ok(response)
}

/// The registry, for one request.
///
/// The database's schema has to be up to date already (`rmod_registry migrate`).
fn registry(
    env: &Env,
) -> Result<Registry<SurrealAccountStore, SurrealSiteStore, SurrealPackageStore, R2BlobStore>> {
    let db = match DATABASE.get() {
        Some(db) => db.clone(),
        None => {
            let db = database(env)?;
            DATABASE.get_or_init(|| db).clone()
        }
    };
    let mut registry = Registry::new(
        SurrealAccountStore::new(db.clone()),
        SurrealSiteStore::new(db.clone()),
        SurrealPackageStore::new(db),
        R2BlobStore::new(env.bucket("ARCHIVES")?),
    );
    registry.max_upload = MAX_UPLOAD;
    registry.archive_limits.max_unpacked_size = MAX_UNPACKED;
    if let Some(names) = optional(env, "RMOD_REGISTRY_RESERVED_NAMES") {
        registry.reserved_names = names.parse::<ReservedNames>().map_err(|e| {
            Error::RustError(format!("RMOD_REGISTRY_RESERVED_NAMES is invalid: {e}"))
        })?;
    }

    let mut web = WebConfig::new(required(env, "RMOD_REGISTRY_PUBLIC_URL")?, "rmod registry")
        .with_search(rmod_registry::web::SEARCH_PATH);
    if let (Some(client_id), Some(api_key)) = (
        optional(env, "RMOD_REGISTRY_WORKOS_CLIENT_ID"),
        optional(env, "RMOD_REGISTRY_WORKOS_API_KEY"),
    ) {
        let mut provider = WorkOsProvider::from_credentials(api_key, client_id);
        if let Some(name) = optional(env, "RMOD_REGISTRY_WORKOS_DISPLAY_NAME") {
            provider = provider.with_display_name(name);
        }
        if let Some(environment) = optional(env, "RMOD_REGISTRY_WORKOS_ENVIRONMENT_CLIENT_ID") {
            provider = provider.with_environment_client_id(environment);
        }
        web = web.with_provider(provider);
    }
    registry.web = web;
    Ok(registry)
}

fn database(env: &Env) -> Result<Database> {
    let credentials = Credentials {
        username: required(env, "RMOD_REGISTRY_DB_USERNAME")?,
        password: required(env, "RMOD_REGISTRY_DB_PASSWORD")?,
    };
    let database = HttpDatabase::new(
        &required(env, "RMOD_REGISTRY_DB")?,
        &optional(env, "RMOD_REGISTRY_DB_NAMESPACE").unwrap_or_else(|| "registry".to_owned()),
        &optional(env, "RMOD_REGISTRY_DB_DATABASE").unwrap_or_else(|| "rmod".to_owned()),
        credentials,
    );
    Ok(database.into())
}

/// A variable or secret of the Worker. Both are read the same way.
fn optional(env: &Env, name: &str) -> Option<String> {
    env.var(name)
        .ok()
        .map(|value| value.to_string())
        .filter(|value| !value.is_empty())
}

fn required(env: &Env, name: &str) -> Result<String> {
    optional(env, name).ok_or_else(|| Error::RustError(format!("{name} is not set")))
}
