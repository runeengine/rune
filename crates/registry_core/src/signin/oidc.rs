//! Signing in with any OpenID Connect provider (Keycloak, Authentik, Entra ID, Google, …).

use super::{
    Authorization, BoxFuture, IdentityProvider, Pkce, SignInError, SignedIn, boxed, http_client,
    json, suggest_login, url_with_query,
};
use crate::accounts::Identity;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

/// Sign-in with an OpenID Connect provider, found from its issuer URL.
///
/// The identity is the issuer URL (without a trailing `/`) and the ID token's `sub`, so
/// registries using the same issuer recognize the same person whatever they call it.
///
/// The ID token comes straight from the provider's token endpoint, as the answer to a
/// request authenticated with the client secret, so its signature is not checked: as OpenID
/// Connect Core 1.0 (3.1.3.7) allows, the TLS connection to the provider vouches for it. Its
/// issuer, audience, expiry and nonce are checked. Use an `https` issuer outside of tests.
#[derive(Debug, Clone)]
pub struct OidcProvider {
    name: String,
    display_name: String,
    issuer: String,
    client_id: String,
    client_secret: String,
    authorization_endpoint: String,
    token_endpoint: String,
    http: reqwest::Client,
}

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
}

#[derive(Serialize, Deserialize)]
struct Continuation {
    verifier: String,
    nonce: String,
}

#[derive(Deserialize)]
struct TokenAnswer {
    id_token: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    sub: String,
    aud: Audience,
    exp: i64,
    nonce: Option<String>,
    preferred_username: Option<String>,
    email: Option<String>,
}

impl OidcProvider {
    /// Reads the provider's configuration from `<issuer>/.well-known/openid-configuration`.
    ///
    /// `name` is used in the registry's URLs, so the client's redirect URI is the registry's
    /// `/auth/<name>/callback`.
    pub async fn discover(
        name: impl Into<String>,
        display_name: impl Into<String>,
        issuer: &str,
        client_id: impl Into<String>,
        client_secret: impl Into<String>,
    ) -> Result<Self, SignInError> {
        let issuer = issuer.trim_end_matches('/').to_owned();
        let http = http_client();
        let discovery: Discovery = json(
            "the OpenID Connect discovery document",
            http.get(format!("{issuer}/.well-known/openid-configuration"))
                .send()
                .await?,
        )
        .await?;
        if discovery.issuer.trim_end_matches('/') != issuer {
            return Err(SignInError::new(format!(
                "the provider at {issuer} calls itself {}",
                discovery.issuer
            )));
        }
        Ok(Self {
            name: name.into(),
            display_name: display_name.into(),
            issuer,
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            authorization_endpoint: discovery.authorization_endpoint,
            token_endpoint: discovery.token_endpoint,
            http,
        })
    }

    /// The provider part of identities from this provider: its issuer URL.
    pub fn provider_id(&self) -> &str {
        &self.issuer
    }
}

/// The claims of a JWT, without checking its signature.
fn decode_claims(token: &str) -> Result<Claims, SignInError> {
    let invalid = |why: String| SignInError::new(format!("invalid ID token: {why}"));
    let payload = token
        .split('.')
        .nth(1)
        .ok_or_else(|| invalid("not a JWT".into()))?;
    let payload = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .map_err(|e| invalid(e.to_string()))?;
    serde_json::from_slice(&payload).map_err(|e| invalid(e.to_string()))
}

impl IdentityProvider for OidcProvider {
    fn name(&self) -> &str {
        &self.name
    }

    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn authorize(&self, redirect_uri: &str, state: &str) -> Result<Authorization, SignInError> {
        let pkce = Pkce::generate();
        let nonce = crate::auth::random_secret();
        let url = url_with_query(
            &self.authorization_endpoint,
            &[
                ("response_type", "code"),
                ("client_id", &self.client_id),
                ("redirect_uri", redirect_uri),
                ("scope", "openid profile email"),
                ("state", state),
                ("nonce", &nonce),
                ("code_challenge", &pkce.challenge),
                ("code_challenge_method", "S256"),
            ],
        )?;
        let continuation = serde_json::to_string(&Continuation {
            verifier: pkce.verifier,
            nonce,
        })
        .expect("the continuation serializes");
        Ok(Authorization { url, continuation })
    }

    fn finish<'a>(
        &'a self,
        redirect_uri: &'a str,
        code: &'a str,
        continuation: &'a str,
    ) -> BoxFuture<'a, Result<SignedIn, SignInError>> {
        boxed(async move {
            let continuation: Continuation = serde_json::from_str(continuation)
                .map_err(|e| SignInError::new(format!("invalid sign-in state: {e}")))?;
            let answer: TokenAnswer = json(
                "the token endpoint",
                self.http
                    .post(&self.token_endpoint)
                    .form(&[
                        ("grant_type", "authorization_code"),
                        ("code", code),
                        ("redirect_uri", redirect_uri),
                        ("code_verifier", &continuation.verifier),
                        ("client_id", &self.client_id),
                        ("client_secret", &self.client_secret),
                    ])
                    .send()
                    .await?,
            )
            .await?;
            let claims = decode_claims(&answer.id_token)?;
            let invalid = |why: &str| SignInError::new(format!("invalid ID token: {why}"));
            if claims.iss.trim_end_matches('/') != self.issuer {
                return Err(invalid("issued by another provider"));
            }
            let audience_ok = match &claims.aud {
                Audience::One(aud) => *aud == self.client_id,
                Audience::Many(auds) => auds.contains(&self.client_id),
            };
            if !audience_ok {
                return Err(invalid("issued for another client"));
            }
            if claims.exp <= jiff::Timestamp::now().as_second() {
                return Err(invalid("expired"));
            }
            if claims.nonce.as_deref() != Some(continuation.nonce.as_str()) {
                return Err(invalid("issued for another sign-in"));
            }
            let suggested_login = claims
                .preferred_username
                .as_deref()
                .and_then(suggest_login)
                .or_else(|| {
                    let email = claims.email.as_deref()?;
                    suggest_login(email.split('@').next()?)
                });
            Ok(SignedIn {
                identity: Identity {
                    provider: self.issuer.clone(),
                    subject: claims.sub,
                },
                suggested_login,
                email: claims.email,
                provider_session: None,
            })
        })
    }
}
