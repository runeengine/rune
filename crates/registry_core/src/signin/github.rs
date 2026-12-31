//! Signing in with GitHub, as an OAuth app.

use super::{
    Authorization, BoxFuture, IdentityProvider, Pkce, SignInError, SignedIn, boxed, http_client,
    json, suggest_login, url_with_query,
};
use crate::accounts::Identity;
use serde::{Deserialize, Serialize};

const GITHUB_WEB: &str = "https://github.com";
const GITHUB_API: &str = "https://api.github.com";

/// Sign-in with a GitHub OAuth app.
///
/// The identity is `github` and the numeric user id, which stays the same when the person
/// renames their GitHub account. A GitHub Enterprise Server is another provider, named
/// `github:<its URL>`.
#[derive(Debug, Clone)]
pub struct GitHubProvider {
    client_id: String,
    client_secret: String,
    web_url: String,
    api_url: String,
    http: reqwest::Client,
}

impl GitHubProvider {
    /// GitHub.com, with the client id and secret of an OAuth app whose callback URL is the
    /// registry's `/auth/github/callback`.
    pub fn new(client_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self {
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            web_url: GITHUB_WEB.to_owned(),
            api_url: GITHUB_API.to_owned(),
            http: http_client(),
        }
    }

    /// Another GitHub: a GitHub Enterprise Server (`https://github.example.com` and
    /// `https://github.example.com/api/v3`) or a stand-in in tests.
    pub fn with_urls(mut self, web_url: impl Into<String>, api_url: impl Into<String>) -> Self {
        self.web_url = web_url.into().trim_end_matches('/').to_owned();
        self.api_url = api_url.into().trim_end_matches('/').to_owned();
        self
    }

    /// The provider part of identities from this GitHub.
    pub fn provider_id(&self) -> String {
        if self.web_url == GITHUB_WEB {
            "github".to_owned()
        } else {
            format!("github:{}", self.web_url)
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Continuation {
    verifier: String,
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

#[derive(Deserialize)]
struct GitHubUser {
    id: u64,
    login: String,
    email: Option<String>,
}

impl IdentityProvider for GitHubProvider {
    fn name(&self) -> &str {
        "github"
    }

    fn display_name(&self) -> &str {
        "GitHub"
    }

    fn authorize(&self, redirect_uri: &str, state: &str) -> Result<Authorization, SignInError> {
        let pkce = Pkce::generate();
        let url = url_with_query(
            &format!("{}/login/oauth/authorize", self.web_url),
            &[
                ("client_id", &self.client_id),
                ("redirect_uri", redirect_uri),
                ("state", state),
                ("code_challenge", &pkce.challenge),
                ("code_challenge_method", "S256"),
            ],
        )?;
        let continuation = serde_json::to_string(&Continuation {
            verifier: pkce.verifier,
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
                "GitHub",
                self.http
                    .post(format!("{}/login/oauth/access_token", self.web_url))
                    .header(reqwest::header::ACCEPT, "application/json")
                    .form(&[
                        ("client_id", self.client_id.as_str()),
                        ("client_secret", &self.client_secret),
                        ("code", code),
                        ("redirect_uri", redirect_uri),
                        ("code_verifier", &continuation.verifier),
                    ])
                    .send()
                    .await?,
            )
            .await?;
            // GitHub reports a refused code with a success status.
            let Some(access_token) = answer.access_token else {
                return Err(SignInError::new(format!(
                    "GitHub refused the sign-in: {}",
                    answer
                        .error_description
                        .or(answer.error)
                        .unwrap_or_else(|| "no access token".to_owned())
                )));
            };
            let user: GitHubUser = json(
                "GitHub",
                self.http
                    .get(format!("{}/user", self.api_url))
                    .bearer_auth(access_token)
                    .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                    .send()
                    .await?,
            )
            .await?;
            Ok(SignedIn {
                identity: Identity {
                    provider: self.provider_id(),
                    subject: user.id.to_string(),
                },
                suggested_login: suggest_login(&user.login),
                email: user.email,
                provider_session: None,
            })
        })
    }
}
