//! Signing in with WorkOS AuthKit, through the official WorkOS SDK.

use super::{Authorization, BoxFuture, IdentityProvider, SignInError, SignedIn, suggest_login};
use crate::accounts::Identity;
use workos::{AuthKitAuthorizationUrlParams, AuthKitPkceCodeExchangeParams};

/// Sign-in with WorkOS AuthKit, which offers whatever the WorkOS environment allows (email,
/// GitHub, Google, enterprise SSO, …) on its hosted page.
///
/// The identity is `workos:<client id>` and the WorkOS user id. A WorkOS environment has
/// its own client id and its own users, so staging and production are different providers,
/// while every registry using the same environment recognizes the same person.
#[derive(Clone)]
pub struct WorkOsProvider {
    client: workos::Client,
    display_name: String,
}

impl WorkOsProvider {
    /// A provider from a WorkOS client built with the environment's API key and client id.
    /// Its redirect URI must be the registry's `/auth/workos/callback`.
    pub fn new(client: workos::Client) -> Self {
        Self {
            client,
            display_name: "WorkOS".to_owned(),
        }
    }

    /// A provider for the WorkOS environment with `api_key` and `client_id`.
    pub fn from_credentials(api_key: impl Into<String>, client_id: impl Into<String>) -> Self {
        Self::new(
            workos::Client::builder()
                .api_key(api_key)
                .client_id(client_id)
                .build(),
        )
    }

    /// Changes the text of the sign-in button.
    pub fn with_display_name(mut self, display_name: impl Into<String>) -> Self {
        self.display_name = display_name.into();
        self
    }

    /// The provider part of identities from this environment.
    pub fn provider_id(&self) -> String {
        format!("workos:{}", self.client.client_id())
    }
}

impl std::fmt::Debug for WorkOsProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkOsProvider")
            .field("client_id", &self.client.client_id())
            .finish_non_exhaustive()
    }
}

fn sdk_error(error: workos::Error) -> SignInError {
    SignInError::new(format!("WorkOS: {error}"))
}

impl IdentityProvider for WorkOsProvider {
    fn name(&self) -> &str {
        "workos"
    }

    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn authorize(&self, redirect_uri: &str, state: &str) -> Result<Authorization, SignInError> {
        let start = self
            .client
            .authkit()
            .pkce_authorization_url(AuthKitAuthorizationUrlParams {
                redirect_uri: redirect_uri.to_owned(),
                provider: Some("authkit".to_owned()),
                state: Some(state.to_owned()),
                ..Default::default()
            })
            .map_err(sdk_error)?;
        Ok(Authorization {
            url: start.url,
            continuation: start.code_verifier,
        })
    }

    fn finish<'a>(
        &'a self,
        _redirect_uri: &'a str,
        code: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<SignedIn, SignInError>> {
        Box::pin(async move {
            let answer = self
                .client
                .authkit()
                .pkce_code_exchange(AuthKitPkceCodeExchangeParams {
                    code: code.to_owned(),
                    code_verifier: continuation.to_owned(),
                })
                .await
                .map_err(sdk_error)?;
            let user = answer.user;
            let suggested_login = user.email.split('@').next().and_then(suggest_login);
            Ok(SignedIn {
                identity: Identity {
                    provider: self.provider_id(),
                    subject: user.id,
                },
                suggested_login,
                email: Some(user.email),
            })
        })
    }
}
