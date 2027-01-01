//! Signing in with identity providers: WorkOS, GitHub and any OpenID Connect provider.
//!
//! Every provider is an OAuth 2.0 authorization code flow, with PKCE where the provider
//! supports it: the registry sends the browser to the provider with
//! [`IdentityProvider::authorize`], keeps the returned continuation until the browser comes
//! back with a code, and exchanges the code for the person's [`Identity`] with
//! [`IdentityProvider::finish`]. The [`web`](crate::web) module drives this from HTTP
//! handlers.
//!
//! The provider part of the identity names the provider itself (see [`Identity`]), so a
//! person signing in to two registries that use the same provider gets the same identity.

mod github;
mod oidc;
#[cfg(feature = "workos")]
mod workos;

pub use github::GitHubProvider;
pub use oidc::OidcProvider;
#[cfg(feature = "workos")]
pub use workos::WorkOsProvider;

use crate::accounts::Identity;
use crate::scopes::{MAX_NAME_LEN, is_valid_name};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use std::fmt;

pub use crate::future::BoxFuture;
use crate::future::boxed;

/// A way to sign in.
pub trait IdentityProvider: Send + Sync {
    /// Name in the registry's URLs (`/auth/<name>/login`), such as `github`. Unique among
    /// a registry's providers.
    fn name(&self) -> &str;

    /// Text of the sign-in button, such as `GitHub`.
    fn display_name(&self) -> &str;

    /// Starts a sign-in: where to send the browser, which will come back to `redirect_uri`
    /// with `state`.
    fn authorize(&self, redirect_uri: &str, state: &str) -> Result<Authorization, SignInError>;

    /// Finishes a sign-in with the `code` the browser came back with, and the continuation
    /// of the [`Authorization`] that started it.
    fn finish<'a>(
        &'a self,
        redirect_uri: &'a str,
        code: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<SignedIn, SignInError>>;

    /// Where to send the browser to end the provider's own `session` (a
    /// [`SignedIn::provider_session`]) when the person signs out of the registry. The
    /// provider sends it on to `return_to`.
    ///
    /// Only for providers whose sign-in belongs to the registries, as WorkOS's does. People
    /// use GitHub, or their employer's OpenID Connect provider, for other things too, and do
    /// not expect a registry to sign them out of it: `None`, the default, leaves it alone.
    fn sign_out_url(&self, _session: &str, _return_to: &str) -> Option<String> {
        None
    }
}

/// A sign-in in progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorization {
    /// Where to send the browser.
    pub url: String,
    /// What the provider needs to finish, such as a PKCE verifier. Kept by the registry,
    /// never sent to the browser.
    pub continuation: String,
}

/// Who signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    pub identity: Identity,
    /// A login to offer when the account is created, already valid (see
    /// [`is_valid_name`](crate::scopes::is_valid_name)). The person may choose another.
    pub suggested_login: Option<String>,
    pub email: Option<String>,
    /// The provider's identifier of its own session, if signing out must end it too (see
    /// [`IdentityProvider::sign_out_url`]).
    pub provider_session: Option<String>,
}

/// Error returned when a sign-in cannot be started or finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInError(pub String);

impl SignInError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for SignInError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SignInError {}

impl From<reqwest::Error> for SignInError {
    fn from(error: reqwest::Error) -> Self {
        Self(format!("request to the identity provider failed: {error}"))
    }
}

/// The closest valid login to `name`, such as a provider's user name or the start of an
/// email address. `None` if nothing is left of it.
pub fn suggest_login(name: &str) -> Option<String> {
    let mut login = String::new();
    for c in name.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            login.push(c);
        } else if !login.is_empty() && !login.ends_with('-') {
            login.push('-');
        }
    }
    login.truncate(MAX_NAME_LEN);
    let login = login.trim_matches('-').to_owned();
    is_valid_name(&login).then_some(login)
}

/// Whether `s` can be a PKCE challenge made with `S256`: 32 bytes in base64url without padding.
pub fn is_pkce_challenge(s: &str) -> bool {
    s.len() == 43
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The PKCE challenge of `verifier`, made with `S256`.
pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// A PKCE verifier and its S256 challenge.
pub(crate) struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).expect("the system random number generator is available");
        let verifier = URL_SAFE_NO_PAD.encode(bytes);
        let challenge = pkce_challenge(&verifier);
        Self {
            verifier,
            challenge,
        }
    }
}

/// `base` with `params` added to its query.
pub(crate) fn url_with_query(base: &str, params: &[(&str, &str)]) -> Result<String, SignInError> {
    let mut url = url::Url::parse(base)
        .map_err(|e| SignInError::new(format!("invalid URL `{base}`: {e}")))?;
    url.query_pairs_mut().extend_pairs(params);
    Ok(url.into())
}

/// An HTTP client for talking to providers.
pub(crate) fn http_client() -> reqwest::Client {
    let client =
        reqwest::Client::builder().user_agent(concat!("registry-core/", env!("CARGO_PKG_VERSION")));
    // In WebAssembly, requests are JavaScript's `fetch`, whose time the host limits.
    #[cfg(not(target_family = "wasm"))]
    let client = client.timeout(std::time::Duration::from_secs(30));
    client.build().expect("the HTTP client builds")
}

/// Reads a JSON answer, turning an error status into a [`SignInError`] that quotes it.
pub(crate) async fn json<T: serde::de::DeserializeOwned>(
    what: &str,
    response: reqwest::Response,
) -> Result<T, SignInError> {
    let status = response.status();
    let body = response.text().await?;
    if !status.is_success() {
        let body: String = body.chars().take(500).collect();
        return Err(SignInError::new(format!(
            "{what} answered {status}: {body}"
        )));
    }
    serde_json::from_str(&body)
        .map_err(|e| SignInError::new(format!("{what} answered unexpectedly: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggested_logins() {
        assert_eq!(suggest_login("Alice.Smith").as_deref(), Some("alice-smith"));
        assert_eq!(suggest_login("--x__y--").as_deref(), Some("x-y"));
        assert_eq!(suggest_login("\u{65e5}\u{672c}"), None);
        assert_eq!(suggest_login(&"ab-".repeat(20)).unwrap().len(), 38);
    }

    #[test]
    fn pkce_challenge_is_s256_of_verifier() {
        let pkce = Pkce::generate();
        assert_eq!(pkce.verifier.len(), 43);
        assert_eq!(
            pkce.challenge,
            URL_SAFE_NO_PAD.encode(Sha256::digest(pkce.verifier.as_bytes()))
        );
        assert!(is_pkce_challenge(&pkce.challenge));
        assert!(!is_pkce_challenge(&pkce.challenge[1..]));
        assert_ne!(Pkce::generate().verifier, pkce.verifier);
    }
}
