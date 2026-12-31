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
use registry_core::web::{WebConfig, WebResult, WebState, page, signed_in_login};
use registry_core::{AccountStore, RegistryKind, ReservedNames};
use std::sync::Arc;

/// Everything the registry needs to serve requests.
#[derive(Debug)]
pub struct Registry<A> {
    pub accounts: A,
    /// The sign-in and account pages: where the registry is and how people sign in.
    pub web: WebConfig,
    /// Names that nobody can take as a login.
    pub reserved_names: ReservedNames,
}

impl<A: AccountStore + 'static> WebState for Registry<A> {
    type Accounts = A;

    fn accounts(&self) -> &A {
        &self.accounts
    }

    fn web(&self) -> &WebConfig {
        &self.web
    }

    fn kind(&self) -> RegistryKind {
        RegistryKind::Rpak
    }

    fn reserved_names(&self) -> &ReservedNames {
        &self.reserved_names
    }
}

/// The registry's routes: the home page, and the sign-in and account pages.
pub fn router<A: AccountStore + 'static>(registry: Arc<Registry<A>>) -> Router {
    Router::new()
        .route("/", get(home::<A>))
        .with_state(Arc::clone(&registry))
        .merge(registry_core::web::router(registry))
}

async fn home<A: AccountStore + 'static>(
    State(registry): State<Arc<Registry<A>>>,
    headers: HeaderMap,
) -> WebResult<Response> {
    let login = signed_in_login(&*registry, &headers).await?;
    let content = html! {
        h1 { (registry.web.site_name) }
        p { "Rpaks cannot be published here yet." }
    };
    Ok(page(&registry.web, login.as_deref(), "", content).into_response())
}
