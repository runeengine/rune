//! Signing in with WorkOS AuthKit.
//!
//! This makes WorkOS's few requests itself rather than through the official SDK, which does not
//! compile for Cloudflare Workers.

use super::{
    Authorization, BoxFuture, IdentityProvider, Pkce, SignInError, SignedIn, boxed, http_client,
    json, suggest_login, url_with_query,
};
use crate::accounts::Identity;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

const API_URL: &str = "https://api.workos.com";

/// Sign-in with WorkOS AuthKit, which offers whatever the WorkOS environment allows (email,
/// GitHub, Google, enterprise SSO, …) on its hosted page.
///
/// The identity is `workos:<environment client id>` and the WorkOS user id. The applications
/// of a WorkOS environment share its users but each have a client id, so the environment is
/// named by the client id of its default application: every registry using the environment
/// recognizes the same person, whichever application it signs in with. Staging and production
/// are different environments, and so different providers.
///
/// A registry signing in with another application than the default one says which that is with
/// [`with_environment_client_id`](Self::with_environment_client_id). Signing in fails if
/// WorkOS names another, rather than making accounts under the wrong identity.
#[derive(Clone)]
pub struct WorkOsProvider {
    http: reqwest::Client,
    api_url: String,
    api_key: String,
    client_id: String,
    environment_client_id: String,
    display_name: String,
}

impl WorkOsProvider {
    /// A provider for the WorkOS application with `api_key` and `client_id`, taken to be the
    /// environment's default application. Its redirect URI must be the registry's
    /// `/auth/workos/callback`.
    pub fn from_credentials(api_key: impl Into<String>, client_id: impl Into<String>) -> Self {
        let client_id = client_id.into();
        Self {
            http: http_client(),
            api_url: API_URL.to_owned(),
            api_key: api_key.into(),
            environment_client_id: client_id.clone(),
            client_id,
            display_name: "WorkOS".to_owned(),
        }
    }

    /// Changes the address of WorkOS's API, for tests.
    pub fn with_api_url(mut self, api_url: impl Into<String>) -> Self {
        self.api_url = api_url.into();
        self
    }

    /// Changes the text of the sign-in button.
    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        self.display_name = display_name.into();
        self
    }

    /// Names the environment by the client id of its default application, needed when signing
    /// in with another of its applications.
    pub fn with_environment_client_id(mut self, client_id: impl Into<String>) -> Self {
        self.environment_client_id = client_id.into();
        self
    }

    /// The provider part of identities from this environment.
    pub fn provider_id(&self) -> String {
        format!("workos:{}", self.environment_client_id)
    }
}

impl std::fmt::Debug for WorkOsProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkOsProvider")
            .field("client_id", &self.client_id)
            .field("environment_client_id", &self.environment_client_id)
            .finish_non_exhaustive()
    }
}

/// Exchanges a code for the person who signed in. The API key is the client secret.
#[derive(Serialize)]
struct CodeExchange<'a> {
    grant_type: &'a str,
    client_id: &'a str,
    client_secret: &'a str,
    code: &'a str,
    code_verifier: &'a str,
}

#[derive(Deserialize)]
struct Authenticated {
    user: WorkOsUser,
    access_token: String,
}

#[derive(Deserialize)]
struct WorkOsUser {
    id: String,
    email: String,
}

/// What is read from an access token.
#[derive(Default, Deserialize)]
struct AccessClaims {
    #[serde(default)]
    iss: String,
    /// The AuthKit session, ended by [`WorkOsProvider::sign_out_url`].
    sid: Option<String>,
}

impl AccessClaims {
    /// The claims of `access_token`, or none if it cannot be read.
    ///
    /// The token's signature is not checked: it comes straight from WorkOS over TLS.
    fn read(access_token: &str) -> Self {
        let claims = || {
            let payload = access_token.split('.').nth(1)?;
            let payload = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
            serde_json::from_slice(&payload).ok()
        };
        claims().unwrap_or_default()
    }

    /// The client id of the environment's default application, from the issuer
    /// (`https://api.workos.com/user_management/client_...`), which is the same for all of
    /// the environment's applications. `None` if the issuer names no client, as in WorkOS's
    /// legacy issuer mode.
    fn environment_client_id(&self) -> Option<&str> {
        let last = self.iss.trim_end_matches('/').rsplit('/').next()?;
        last.starts_with("client_").then_some(last)
    }
}

impl IdentityProvider for WorkOsProvider {
    fn name(&self) -> &str {
        "workos"
    }

    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn authorize(&self, redirect_uri: &str, state: &str) -> Result<Authorization, SignInError> {
        let pkce = Pkce::generate();
        let url = url_with_query(
            &format!("{}/user_management/authorize", self.api_url),
            &[
                ("client_id", &self.client_id),
                ("redirect_uri", redirect_uri),
                ("response_type", "code"),
                ("provider", "authkit"),
                ("state", state),
                ("code_challenge", &pkce.challenge),
                ("code_challenge_method", "S256"),
            ],
        )?;
        Ok(Authorization {
            url,
            continuation: pkce.verifier,
        })
    }

    fn finish<'a>(
        &'a self,
        _redirect_uri: &'a str,
        code: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<SignedIn, SignInError>> {
        boxed(async move {
            let response = self
                .http
                .post(format!("{}/user_management/authenticate", self.api_url))
                .json(&CodeExchange {
                    grant_type: "authorization_code",
                    client_id: &self.client_id,
                    client_secret: &self.api_key,
                    code,
                    code_verifier: continuation,
                })
                .send()
                .await?;
            let answer: Authenticated = json("WorkOS", response).await?;
            let claims = AccessClaims::read(&answer.access_token);
            if let Some(actual) = claims.environment_client_id()
                && actual != self.environment_client_id
            {
                return Err(SignInError::new(format!(
                    "WorkOS: the environment's default application is {actual}, not {}; \
                     set it as the environment's client id",
                    self.environment_client_id
                )));
            }
            let user = answer.user;
            let suggested_login = user.email.split('@').next().and_then(suggest_login);
            Ok(SignedIn {
                identity: Identity {
                    provider: self.provider_id(),
                    subject: user.id,
                },
                suggested_login,
                email: Some(user.email),
                provider_session: claims.sid,
            })
        })
    }

    fn sign_out_url(&self, session: &str, return_to: &str) -> Option<String> {
        url_with_query(
            &format!("{}/user_management/sessions/logout", self.api_url),
            &[("session_id", session), ("return_to", return_to)],
        )
        .ok()
    }
}
