//! [`AccountsClient`]: accounts and scopes kept by an accounts server, asked over HTTP.

use crate::StoreError;
use crate::accounts::{AccountDirectory, UserId};
use crate::future::boxed;
use crate::scopes::{Scope, ScopeAccess, ScopeId, ScopeMember, ScopeRole, is_valid_name};
use accounts_api::{
    AccessAnswer, CodeExchange, ErrorBody, Logins, LoginsQuery, Role, ScopeAnswer, SignInAnswer,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::time::Duration;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// How long the accounts server may take to answer. Short, so that one that hangs is like one that
/// is down.
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// A request to the accounts server: a `POST` of JSON if it has a body, else a `GET`.
pub struct AccountsRequest {
    /// Path and query.
    pub path: String,
    pub body: Option<String>,
    /// Sent as `Authorization: Bearer <key>`.
    pub key: String,
}

/// What the accounts server answered, whatever its status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountsAnswer {
    pub status: u16,
    pub body: Vec<u8>,
}

/// How requests get to the accounts server. An error is that it could not be reached, or did not
/// answer within [`TIMEOUT`].
pub trait AccountsTransport: Send + Sync {
    fn send(
        &self,
        request: AccountsRequest,
    ) -> impl Future<Output = Result<AccountsAnswer, BoxError>> + Send;
}

/// Reaches the accounts server at its address.
#[derive(Debug, Clone)]
pub struct HttpTransport {
    client: reqwest::Client,
    server: String,
    timeout: Duration,
}

impl HttpTransport {
    /// For the server at `server`, such as `https://accounts.example.com`. Sends nothing yet.
    pub fn new(server: &str) -> Self {
        Self {
            client: reqwest::Client::new(),
            server: server.trim_end_matches('/').to_owned(),
            timeout: TIMEOUT,
        }
    }

    #[cfg(test)]
    fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

impl AccountsTransport for HttpTransport {
    fn send(
        &self,
        request: AccountsRequest,
    ) -> impl Future<Output = Result<AccountsAnswer, BoxError>> + Send {
        boxed(async move {
            let url = format!("{}{}", self.server, request.path);
            let builder = match request.body {
                Some(body) => {
                    let post = self.client.post(url);
                    post.header("Content-Type", "application/json").body(body)
                }
                None => self.client.get(url),
            };
            let response = builder
                .timeout(self.timeout)
                .bearer_auth(request.key)
                .send()
                .await?;
            Ok(AccountsAnswer {
                status: response.status().as_u16(),
                body: response.bytes().await?.to_vec(),
            })
        })
    }
}

/// Someone who signed in at the accounts server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedInAccount {
    pub id: UserId,
    pub login: String,
    /// What signs the browser out there. A secret.
    pub session: String,
}

/// The accounts and scopes of an accounts server. It can only read them.
///
/// While the server cannot be reached, everything fails with [`StoreError::Unavailable`].
#[derive(Clone)]
pub struct AccountsClient<T> {
    transport: T,
    key: String,
}

impl<T> fmt::Debug for AccountsClient<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountsClient").finish_non_exhaustive()
    }
}

impl<T: AccountsTransport> AccountsClient<T> {
    /// `key` is the one that the accounts server knows this site by.
    pub fn new(transport: T, key: impl Into<String>) -> Self {
        Self {
            transport,
            key: key.into(),
        }
    }

    /// Exchanges the `code` that a browser came back with. `None` if it is not valid.
    pub async fn exchange(
        &self,
        code: String,
        code_verifier: String,
    ) -> Result<Option<SignedInAccount>, StoreError> {
        let exchange = CodeExchange {
            code,
            code_verifier,
        };
        let answer: SignInAnswer = self.post(accounts_api::SIGN_INS, &exchange).await?;
        Ok(answer.sign_in.map(|sign_in| SignedInAccount {
            id: UserId(sign_in.user),
            login: sign_in.login,
            session: sign_in.session,
        }))
    }

    async fn post<R: DeserializeOwned>(
        &self,
        path: &str,
        body: &impl Serialize,
    ) -> Result<R, StoreError> {
        let body = serde_json::to_string(body).expect("the request serializes");
        self.send(path.to_owned(), Some(body)).await
    }

    async fn send<R: DeserializeOwned>(
        &self,
        path: String,
        body: Option<String>,
    ) -> Result<R, StoreError> {
        let request = AccountsRequest {
            path,
            body,
            key: self.key.clone(),
        };
        let answer = self.transport.send(request).await;
        let AccountsAnswer { status, body } = answer.map_err(StoreError::Unavailable)?;
        if status == 200 {
            return serde_json::from_slice(&body).map_err(|e| {
                StoreError::Backend(
                    format!("the accounts server answered unexpectedly: {e}").into(),
                )
            });
        }
        let message = match serde_json::from_slice::<ErrorBody>(&body) {
            Ok(error) => format!("the accounts server answered {status}: {}", error.message),
            Err(_) => format!("the accounts server answered {status}"),
        };
        // It, or a proxy before it, is failing. Anything else is a mistake that waiting does not
        // help, such as a wrong key.
        Err(match status {
            500..=599 => StoreError::Unavailable(message.into()),
            _ => StoreError::Backend(message.into()),
        })
    }
}

fn role(role: Role) -> ScopeRole {
    match role {
        Role::Member => ScopeRole::Member,
        Role::Admin => ScopeRole::Admin,
    }
}

impl<T: AccountsTransport> AccountDirectory for AccountsClient<T> {
    async fn logins(&self, ids: &[UserId]) -> Result<HashMap<UserId, String>, StoreError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let ids = ids.iter().map(|id| id.0.clone()).collect();
        let answer: Logins = self
            .post(accounts_api::LOGINS, &LoginsQuery { ids })
            .await?;
        let logins = answer.logins.into_iter();
        Ok(logins.map(|(id, login)| (UserId(id), login)).collect())
    }

    async fn scope(&self, name: &str) -> Result<Option<Scope>, StoreError> {
        // Nothing else belongs in a path.
        if !is_valid_name(name) {
            return Ok(None);
        }
        let answer: ScopeAnswer = self.send(accounts_api::scope(name), None).await?;
        Ok(answer.scope.map(|scope| Scope {
            id: ScopeId(scope.id),
            name: scope.name,
            members: scope
                .members
                .into_iter()
                .map(|member| ScopeMember {
                    user: UserId(member.user),
                    login: member.login,
                    role: role(member.role),
                })
                .collect(),
        }))
    }

    async fn scope_access(
        &self,
        name: &str,
        user: &UserId,
    ) -> Result<Option<ScopeAccess>, StoreError> {
        if !is_valid_name(name) {
            return Ok(None);
        }
        let user: String = url::form_urlencoded::byte_serialize(user.0.as_bytes()).collect();
        let path = format!("{}?user={user}", accounts_api::scope_access(name));
        let answer: AccessAnswer = self.send(path, None).await?;
        Ok(answer.access.map(|access| ScopeAccess {
            scope: ScopeId(access.scope),
            login: access.login,
            role: access.role.map(role),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    struct Answers(u16, &'static str);

    impl AccountsTransport for Answers {
        async fn send(&self, _: AccountsRequest) -> Result<AccountsAnswer, BoxError> {
            Ok(AccountsAnswer {
                status: self.0,
                body: self.1.into(),
            })
        }
    }

    #[tokio::test]
    async fn failures_are_told_apart() {
        let scope = async |status, body| {
            let client = AccountsClient::new(Answers(status, body), "key");
            client.scope("alice").await
        };
        assert_eq!(scope(200, r#"{"scope":null}"#).await.unwrap(), None);
        for (status, body) in [(500, ""), (503, "busy"), (502, r#"{"message":"down"}"#)] {
            let error = scope(status, body).await.unwrap_err();
            assert!(matches!(error, StoreError::Unavailable(_)), "{error}");
        }
        // Such as a wrong address or key.
        for (status, body) in [(200, "<html>"), (404, ""), (401, r#"{"message":"no key"}"#)] {
            let error = scope(status, body).await.unwrap_err();
            assert!(matches!(error, StoreError::Backend(_)), "{error}");
        }
    }

    #[tokio::test]
    async fn invalid_names_are_not_asked_for() {
        let client = AccountsClient::new(Answers(500, ""), "key");
        for name in ["", "../logins", "a/b", "a?b"] {
            assert_eq!(client.scope(name).await.unwrap(), None);
            let access = client.scope_access(name, &UserId("u".into())).await;
            assert_eq!(access.unwrap(), None);
        }
    }

    #[tokio::test]
    async fn servers_that_hang_or_are_down_are_unavailable() {
        // It accepts connections, as the system does so, and never answers.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let transport = HttpTransport::new(&address).with_timeout(Duration::from_millis(200));
        let client = AccountsClient::new(transport, "key");
        let hangs = client.scope("alice").await;
        assert!(matches!(hangs, Err(StoreError::Unavailable(_))));
        drop(listener);
        let down = client.scope("alice").await;
        assert!(matches!(down, Err(StoreError::Unavailable(_))));
    }
}
