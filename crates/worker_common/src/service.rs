//! [`ServiceTransport`]: the accounts server as another Worker.

use registry_core::accounts_client::{AccountsAnswer, AccountsRequest, AccountsTransport, TIMEOUT};
use worker::send::SendFuture;
use worker::{Delay, Fetcher, Headers, Method, RequestInit, Response};

/// Reaches the accounts server through a service binding.
#[derive(Debug, Clone)]
pub struct ServiceTransport {
    service: Fetcher,
    server: String,
}

impl ServiceTransport {
    /// For the server that `service` is bound to. `server` is its address: requests do not go there,
    /// but have to have one.
    pub fn new(service: Fetcher, server: &str) -> Self {
        Self {
            service,
            server: server.trim_end_matches('/').to_owned(),
        }
    }

    async fn ask(&self, request: AccountsRequest) -> worker::Result<AccountsAnswer> {
        let headers = Headers::new();
        headers.set("Authorization", &format!("Bearer {}", request.key))?;
        let mut init = RequestInit::new();
        if let Some(body) = request.body {
            headers.set("Content-Type", "application/json")?;
            init.with_method(Method::Post).with_body(Some(body.into()));
        }
        init.with_headers(headers);
        let url = format!("{}{}", self.server, request.path);
        let answer = self.service.fetch(url, Some(init)).await?;
        let mut answer = Response::try_from(answer)?;
        Ok(AccountsAnswer {
            status: answer.status_code(),
            body: answer.bytes().await?,
        })
    }
}

impl AccountsTransport for ServiceTransport {
    fn send(
        &self,
        request: AccountsRequest,
    ) -> impl Future<Output = Result<AccountsAnswer, Box<dyn std::error::Error + Send + Sync>>> + Send
    {
        SendFuture::new(async move {
            tokio::select! {
                answer = self.ask(request) => answer.map_err(|e| e.to_string().into()),
                () = Delay::from(TIMEOUT) => Err("the accounts server takes too long".into()),
            }
        })
    }
}
