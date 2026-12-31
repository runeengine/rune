//! The rmod registry on Cloudflare Workers: the same routes as the `rmod_registry` server, with
//! the database on a SurrealDB server, archives in R2, and the accounts at the accounts server, which is
//! another Worker.
#![cfg(target_family = "wasm")]

mod blobs;

use axum::http::StatusCode;
use axum::response::IntoResponse;
use blobs::R2BlobStore;
use registry_core::AccountsClient;
use registry_core::surreal::{Database, SurrealSiteStore};
use registry_core::web::{AccountsServer, WebConfig};
use rmod_registry::{Registry, SurrealPackageStore, router_with_accounts_server};
use std::sync::{Arc, OnceLock};
use tower::ServiceExt;
use worker::{Context, Env, HttpRequest, Result, event};
use worker_common::{ServiceTransport, Settings, log};

/// Largest archive accepted, in bytes, and what it may expand to. A Worker has 128 MiB of memory
/// for the requests it answers at the same time, and publishing holds both in it.
const MAX_UPLOAD: usize = 16 * 1024 * 1024;
const MAX_UNPACKED: u64 = 32 * 1024 * 1024;

type OfficialRegistry =
    Registry<AccountsClient<ServiceTransport>, SurrealSiteStore, SurrealPackageStore, R2BlobStore>;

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
    let Ok(response) = router_with_accounts_server(Arc::new(registry))
        .oneshot(request)
        .await;
    Ok(response)
}

/// The registry, for one request.
///
/// The database's schema has to be up to date already (`rmod_registry migrate`).
fn registry(env: &Env) -> Result<OfficialRegistry> {
    let settings = Settings::new(env, "RMOD_REGISTRY_");
    let db = match DATABASE.get() {
        Some(db) => db.clone(),
        None => {
            let db = settings.database("rmod")?;
            DATABASE.get_or_init(|| db).clone()
        }
    };
    let server = settings.required("ACCOUNTS_SERVER")?;
    let transport = ServiceTransport::new(env.service("ACCOUNTS")?, &server);
    let mut registry = Registry::new(
        AccountsClient::new(transport, settings.required("ACCOUNTS_SERVER_KEY")?),
        SurrealSiteStore::new(db.clone()),
        SurrealPackageStore::new(db),
        R2BlobStore::new(env.bucket("ARCHIVES")?),
    );
    registry.max_upload = MAX_UPLOAD;
    registry.archive_limits.max_unpacked_size = MAX_UNPACKED;
    let site = settings
        .optional("ACCOUNTS_SERVER_SITE")
        .unwrap_or_else(|| "rmod".to_owned());
    registry.web = WebConfig::new(settings.required("PUBLIC_URL")?, "rmod registry")
        .with_search(rmod_registry::web::SEARCH_PATH)
        .with_accounts_server(AccountsServer::new(server, site));
    Ok(registry)
}
