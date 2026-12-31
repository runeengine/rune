//! Web server for the rpak registry, where rpak packages are published and downloaded.
//!
//! For now [`router`] only serves a home page and the sign-in and account pages of
//! [`registry_core::web`], over a [`Registry`]. The `rpak_registry` binary runs it over
//! SurrealDB; tests use the in-memory store.

use axum::Router;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use maud::html;
use registry_core::accounts_client::AccountsTransport;
use registry_core::web::{
    SignInAtServer, SignInPages, TokenPages, WebConfig, WebResult, WebState, page, signed_in_login,
};
use registry_core::{AccountStore, AccountsClient, RegistryKind, ReservedNames, SiteStore};
use std::sync::Arc;

/// Everything the registry needs to serve requests.
#[derive(Debug)]
pub struct Registry<A, S> {
    pub accounts: A,
    /// The tokens and sessions of this registry.
    pub site: S,
    /// The sign-in and account pages: where the registry is and how people sign in.
    pub web: WebConfig,
    /// Names that nobody can take as a login.
    pub reserved_names: ReservedNames,
}

impl<A, S> WebState for Registry<A, S>
where
    A: Send + Sync + 'static,
    S: SiteStore + 'static,
{
    type Site = S;

    fn site(&self) -> &S {
        &self.site
    }

    fn web(&self) -> &WebConfig {
        &self.web
    }
}

impl<A, S> TokenPages for Registry<A, S>
where
    A: Send + Sync + 'static,
    S: SiteStore + 'static,
{
    fn kind(&self) -> RegistryKind {
        RegistryKind::Rpak
    }
}

impl<A, S> SignInPages for Registry<A, S>
where
    A: AccountStore + 'static,
    S: SiteStore + 'static,
{
    type Accounts = A;

    fn accounts(&self) -> &A {
        &self.accounts
    }

    fn reserved_names(&self) -> &ReservedNames {
        &self.reserved_names
    }
}

impl<T, S> SignInAtServer for Registry<AccountsClient<T>, S>
where
    T: AccountsTransport + 'static,
    S: SiteStore + 'static,
{
    type Transport = T;

    fn accounts_client(&self) -> &AccountsClient<T> {
        &self.accounts
    }
}

/// The registry's routes: the home page, and the sign-in and account pages.
pub fn router<A: AccountStore + 'static, S: SiteStore + 'static>(
    registry: Arc<Registry<A, S>>,
) -> Router {
    Router::new()
        .route("/", get(home::<A, S>))
        .with_state(Arc::clone(&registry))
        .merge(registry_core::web::router(registry))
}

/// The routes of a registry whose accounts an accounts server keeps, where people sign in.
pub fn router_with_accounts_server<T: AccountsTransport + 'static, S: SiteStore + 'static>(
    registry: Arc<Registry<AccountsClient<T>, S>>,
) -> Router {
    Router::new()
        .route("/", get(home::<AccountsClient<T>, S>))
        .with_state(Arc::clone(&registry))
        .merge(registry_core::web::sign_in_at_server_router(
            registry.clone(),
        ))
        .merge(registry_core::web::token_router(registry))
}

async fn home<A, S: SiteStore>(
    State(registry): State<Arc<Registry<A, S>>>,
    headers: HeaderMap,
) -> WebResult<Response> {
    let login = signed_in_login(&registry.site, &headers).await?;
    let content = html! {
        h1 { (registry.web.site_name) }
        p { "Rpaks cannot be published here yet." }
    };
    Ok(page(&registry.web, login.as_deref(), "", content).into_response())
}
