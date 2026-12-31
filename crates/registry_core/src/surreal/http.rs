//! [`HttpDatabase`]: a SurrealDB server, with one HTTP request for each query.
//!
//! The SDK keeps a session on the server over HTTP too: to connect, it checks the server's
//! health, opens the session, signs in and selects the database, each with a request, and closes
//! the session in the end. A Cloudflare Worker would do so for every request it answers, since it
//! cannot use the connection of another. This needs none of it: each query names the database and
//! carries a token, which is asked for once and kept until the server refuses it.

use super::Credentials;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use surrealdb::Error;
use surrealdb::types::{Value, Variables};
use surrealdb_rpc::{DbResult, wire};

/// How long the server may take to answer a query.
const TIMEOUT: Duration = Duration::from_secs(10);

/// A database on a SurrealDB server. Clones share the token.
#[derive(Clone)]
pub struct HttpDatabase(Arc<Inner>);

struct Inner {
    client: reqwest::Client,
    /// URL of the server, without a slash at the end.
    server: String,
    namespace: String,
    database: String,
    credentials: Credentials,
    token: Mutex<Option<String>>,
}

impl fmt::Debug for HttpDatabase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpDatabase")
            .field("server", &self.0.server)
            .field("namespace", &self.0.namespace)
            .field("database", &self.0.database)
            .finish_non_exhaustive()
    }
}

impl HttpDatabase {
    /// The database of the server at `server` (`https://<host>`). Sends nothing yet.
    pub fn new(server: &str, namespace: &str, database: &str, credentials: Credentials) -> Self {
        HttpDatabase(Arc::new(Inner {
            client: reqwest::Client::new(),
            server: server.trim_end_matches('/').to_owned(),
            namespace: namespace.to_owned(),
            database: database.to_owned(),
            credentials,
            token: Mutex::new(None),
        }))
    }

    /// Runs `sql` and returns the result of each statement.
    pub(super) async fn query(
        &self,
        sql: &str,
        variables: &Variables,
    ) -> Result<Vec<Result<Value, Error>>, Error> {
        let body = wire::encode_query(None, None, None, sql, variables)
            .ok_or_else(|| Error::internal("a variable of the query cannot be sent".to_owned()))?;
        let kept = self.token().clone();
        let mut answer = None;
        if let Some(token) = kept {
            answer = self.send(&token, body.clone()).await?;
        }
        // No token yet, or not valid anymore. The server checks it before it runs anything.
        let answer = match answer {
            Some(answer) => answer,
            None => {
                let token = self.sign_in().await?;
                *self.token() = Some(token.clone());
                self.send(&token, body).await?.ok_or_else(|| {
                    Error::internal("the database refuses the token it just gave".to_owned())
                })?
            }
        };
        match surrealdb_rpc::db_response_from_bytes(&answer)?.result? {
            DbResult::Query(results) => Ok(results.into_iter().map(|r| r.result).collect()),
            _ => Err(Error::internal(
                "the database's answer is not that of a query".to_owned(),
            )),
        }
    }

    /// The kept token. Not to be held while waiting for the server.
    fn token(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.0.token.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Sends a query, or returns `None` if the server does not accept the token.
    async fn send(&self, token: &str, body: Vec<u8>) -> Result<Option<Vec<u8>>, Error> {
        let inner = &*self.0;
        let response = inner
            .client
            .post(format!("{}/rpc", inner.server))
            .timeout(TIMEOUT)
            .bearer_auth(token)
            .header("Surreal-NS", &inner.namespace)
            .header("Surreal-DB", &inner.database)
            .header("Content-Type", wire::CONTENT_TYPE)
            .header("Accept", wire::ACCEPT)
            .body(body)
            .send()
            .await
            .map_err(unreachable)?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Ok(None);
        }
        let response = response.error_for_status().map_err(unreachable)?;
        Ok(Some(response.bytes().await.map_err(unreachable)?.to_vec()))
    }

    /// Asks the server for a token, which is valid for an hour by default.
    async fn sign_in(&self) -> Result<String, Error> {
        let inner = &*self.0;
        let body = serde_json::json!({
            "ns": inner.namespace,
            "db": inner.database,
            "user": inner.credentials.username,
            "pass": inner.credentials.password,
        });
        let answer = inner
            .client
            .post(format!("{}/signin", inner.server))
            .timeout(TIMEOUT)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .body(body.to_string())
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .map_err(|e| Error::internal(format!("cannot sign in to the database: {e}")))?
            .bytes()
            .await
            .map_err(unreachable)?;
        serde_json::from_slice::<serde_json::Value>(&answer)
            .ok()
            .and_then(|answer| Some(answer.get("token")?.as_str()?.to_owned()))
            .ok_or_else(|| Error::internal("the database gave no token".to_owned()))
    }
}

fn unreachable(error: reqwest::Error) -> Error {
    Error::internal(format!("cannot query the database: {error}"))
}

#[cfg(test)]
mod tests {
    use super::super::{
        AccountDirectory, AccountStore, COMPONENT, Database, MIGRATIONS, SurrealAccountStore,
        SurrealSiteStore, connect, migrate,
    };
    use super::*;
    use axum::Router;
    use axum::body::Bytes;
    use axum::extract::State;
    use axum::http::{HeaderMap, StatusCode};
    use axum::response::IntoResponse;
    use axum::routing::post;
    use std::sync::atomic::{AtomicU32, Ordering};
    use surrealdb::types::SurrealValue;
    use surrealdb_rpc::{DbResponse, QueryResult, QueryType};

    /// A server that answers as SurrealDB does, from an embedded database. The token it accepts
    /// is `token-<number of sign-ins>`: signing in again ends the one before.
    struct Server {
        database: Database,
        sign_ins: AtomicU32,
        queries: AtomicU32,
    }

    async fn sign_in(State(server): State<Arc<Server>>, body: String) -> impl IntoResponse {
        let sent: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!((&sent["ns"], &sent["db"]), (&"n".into(), &"d".into()));
        if sent["user"] != "registry" || sent["pass"] != "secret" {
            return (StatusCode::UNAUTHORIZED, String::new());
        }
        let number = server.sign_ins.fetch_add(1, Ordering::SeqCst) + 1;
        let answer = serde_json::json!({ "code": 200, "token": format!("token-{number}") });
        (StatusCode::OK, answer.to_string())
    }

    async fn rpc(
        State(server): State<Arc<Server>>,
        headers: HeaderMap,
        body: Bytes,
    ) -> impl IntoResponse {
        let token = format!("Bearer token-{}", server.sign_ins.load(Ordering::SeqCst));
        if headers["authorization"] != token {
            return (StatusCode::UNAUTHORIZED, Vec::new());
        }
        assert_eq!(headers["surreal-ns"], "n");
        assert_eq!(headers["surreal-db"], "d");
        server.queries.fetch_add(1, Ordering::SeqCst);
        let Value::Object(mut request) = wire::decode(&body).unwrap() else {
            panic!("not a request");
        };
        let params: Vec<Value> = Vec::from_value(request.remove("params").unwrap()).unwrap();
        let [Value::String(sql), Value::Object(variables)] = &params[..] else {
            panic!("not a query: {params:?}");
        };
        let mut query = server.database.query(sql.clone());
        for (name, value) in variables.iter() {
            query = query.bind((name.as_str(), value.clone()));
        }
        let result = query.await.map(|response| {
            let results = response.0.into_iter().map(|result| QueryResult {
                time: Duration::ZERO,
                result,
                query_type: QueryType::Other,
            });
            DbResult::Query(results.collect())
        });
        let answer = DbResponse::new(None, None, result).into_value();
        (StatusCode::OK, wire::encode(&answer).unwrap())
    }

    async fn serve() -> (String, Arc<Server>) {
        let database = connect("mem://", "test", "test", None).await.unwrap();
        migrate(&database, COMPONENT, MIGRATIONS).await.unwrap();
        let server = Arc::new(Server {
            database,
            sign_ins: AtomicU32::new(0),
            queries: AtomicU32::new(0),
        });
        let router = Router::new()
            .route("/signin", post(sign_in))
            .route("/rpc", post(rpc))
            .with_state(server.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        (url, server)
    }

    fn database(url: &str, password: &str) -> Database {
        let credentials = Credentials {
            username: "registry".to_owned(),
            password: password.to_owned(),
        };
        HttpDatabase::new(url, "n", "d", credentials).into()
    }

    #[tokio::test]
    async fn stores_work_over_http() {
        let (url, server) = serve().await;
        let store = SurrealAccountStore::new(database(&url, "secret"));
        crate::accounts::exercise(&store).await;
        crate::site::exercise(&SurrealSiteStore::new(store.db.clone())).await;
        assert_eq!(server.sign_ins.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn scopes_work_over_http() {
        let (url, _server) = serve().await;
        let store = SurrealAccountStore::new(database(&url, "secret"));
        crate::accounts::exercise_scopes(&store).await;
    }

    #[tokio::test]
    async fn registries_ask_each_question_once() {
        let (url, server) = serve().await;
        let store = SurrealAccountStore::new(database(&url, "secret"));
        crate::accounts::exercise_scopes(&store).await;
        let member = store
            .scope("acme")
            .await
            .unwrap()
            .unwrap()
            .members
            .remove(0);

        let asked = || server.queries.swap(0, Ordering::SeqCst);
        asked();
        store.scope("acme").await.unwrap();
        assert_eq!(asked(), 1);
        store.scope_access("acme", &member.user).await.unwrap();
        assert_eq!(asked(), 1);
        store.logins(&[member.user]).await.unwrap();
        assert_eq!(asked(), 1);
    }

    #[tokio::test]
    async fn tokens_are_kept_until_refused() {
        let (url, server) = serve().await;
        let database = database(&url, "secret");
        let store = SurrealAccountStore::new(database.clone());
        for _ in 0..3 {
            store.users().await.unwrap();
        }
        assert_eq!(server.sign_ins.load(Ordering::SeqCst), 1);
        assert_eq!(server.queries.load(Ordering::SeqCst), 3);

        // As when the token expires.
        server.sign_ins.fetch_add(1, Ordering::SeqCst);
        SurrealAccountStore::new(database).users().await.unwrap();
        assert_eq!(server.sign_ins.load(Ordering::SeqCst), 3);
        assert_eq!(server.queries.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn failures_are_errors() {
        let (url, _server) = serve().await;
        let refused = database(&url, "wrong").query("RETURN 1").await;
        let error = refused.unwrap_err().to_string();
        assert!(error.contains("cannot sign in"), "{error}");
        assert!(!error.contains("wrong"), "{error}");

        let failed = database(&url, "secret").query("THROW 'no'; RETURN 1").await;
        assert!(failed.unwrap().check().is_err());

        // Nothing listens there.
        let nowhere = database("http://127.0.0.1:1", "secret");
        nowhere.query("RETURN 1").await.unwrap_err();
    }
}
