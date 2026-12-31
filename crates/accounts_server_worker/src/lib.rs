//! The accounts server on Cloudflare Workers: the same routes as the `accounts_server` server, with
//! the database on a SurrealDB server.
#![cfg(target_family = "wasm")]

use accounts_server::{AccountsServer, Sites, router};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use registry_core::ReservedNames;
use registry_core::surreal::{Database, SurrealAccountStore, SurrealSiteStore};
use registry_core::web::WebConfig;
use std::sync::{Arc, OnceLock};
use tower::ServiceExt;
use worker::{Context, Env, HttpRequest, Result, event};
use worker_common::{Settings, log};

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
    let server = match server(&env) {
        Ok(server) => server,
        Err(error) => {
            // Not for the client, whom the settings do not concern.
            tracing::error!("{error}");
            let message = "The accounts server is unavailable. Try again later.";
            return Ok((StatusCode::SERVICE_UNAVAILABLE, message).into_response());
        }
    };
    let Ok(response) = router(Arc::new(server)).oneshot(request).await;
    Ok(response)
}

/// The server, for one request.
///
/// The database's schema has to be up to date already (`accounts_server migrate`).
fn server(env: &Env) -> Result<AccountsServer<SurrealAccountStore, SurrealSiteStore>> {
    let settings = Settings::new(env, "ACCOUNTS_SERVER_");
    let db = match DATABASE.get() {
        Some(db) => db.clone(),
        None => {
            let db = settings.database("accounts")?;
            DATABASE.get_or_init(|| db).clone()
        }
    };
    let sites = Sites::parse(
        &settings.required("SITES")?,
        &settings.required("SITE_KEYS")?,
    )
    .map_err(|e| settings.invalid("SITES or SITE_KEYS", e))?;
    // Required, as without it anyone could take the names of this project.
    let reserved_names = settings
        .required("RESERVED_NAMES")?
        .parse::<ReservedNames>()
        .map_err(|e| settings.invalid("RESERVED_NAMES", e))?;
    let site_name = settings
        .optional("SITE_NAME")
        .unwrap_or_else(|| "accounts server".to_owned());
    let mut web = WebConfig::new(settings.required("PUBLIC_URL")?, site_name);
    if let Some(provider) = settings.workos() {
        web = web.with_provider(provider);
    }
    Ok(AccountsServer {
        accounts: SurrealAccountStore::new(db.clone()),
        site: SurrealSiteStore::new(db),
        web,
        reserved_names,
        sites,
    })
}
