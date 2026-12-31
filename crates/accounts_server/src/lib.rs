//! The accounts server: the accounts, logins and scopes that several registries share.
//!
//! People sign in here with an identity provider, choose a login and manage scopes, on the pages of
//! [`registry_core::web`], which also has the API that `scribe` manages scopes with. Sites, such as
//! registries, send them here to sign in ([`pages`]), and ask for logins, scopes and who may publish
//! in them ([`api`]). Both only work for the sites it is told of ([`Sites`]).
//!
//! The `accounts_server` binary runs [`router`] over SurrealDB; tests use the in-memory stores.

mod api;
mod pages;
mod sites;

pub use sites::{Site, Sites};

use axum::Router;
use registry_core::web::{SignInPages, TokenPages, WebConfig, WebState};
use registry_core::{AccountStore, ReservedNames, SiteStore, TokenKind};
use std::sync::Arc;

/// Everything the server needs to serve requests.
#[derive(Debug)]
pub struct AccountsServer<A, S> {
    pub accounts: A,
    /// The browsers signed in here, the tokens made here, and the codes given to sites.
    pub site: S,
    /// Where the server is and how people sign in.
    pub web: WebConfig,
    /// Names that no account or scope can be made with.
    pub reserved_names: ReservedNames,
    /// Who may ask, and have people sign in here.
    pub sites: Sites,
}

impl<A: AccountStore + 'static, S: SiteStore + 'static> WebState for AccountsServer<A, S> {
    type Site = S;

    fn site(&self) -> &S {
        &self.site
    }

    fn web(&self) -> &WebConfig {
        &self.web
    }
}

impl<A: AccountStore + 'static, S: SiteStore + 'static> SignInPages for AccountsServer<A, S> {
    type Accounts = A;

    fn accounts(&self) -> &A {
        &self.accounts
    }

    fn reserved_names(&self) -> &ReservedNames {
        &self.reserved_names
    }
}

impl<A: AccountStore + 'static, S: SiteStore + 'static> TokenPages for AccountsServer<A, S> {
    fn kind(&self) -> TokenKind {
        TokenKind::Account
    }
}

/// The server's routes: the API for sites, the pages to sign in and out, the account page, and
/// managing scopes.
pub fn router<A: AccountStore + 'static, S: SiteStore + 'static>(
    server: Arc<AccountsServer<A, S>>,
) -> Router {
    api::router(server.clone())
        .merge(pages::router(server.clone()))
        .merge(registry_core::web::router(server))
}
