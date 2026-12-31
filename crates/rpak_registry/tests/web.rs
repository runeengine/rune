//! The pages, over the in-memory account store.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use registry_core::signin::WorkOsProvider;
use registry_core::web::WebConfig;
use registry_core::{MemoryAccountStore, MemorySiteStore};
use rpak_registry::{Registry, router};
use std::sync::Arc;
use tower::ServiceExt;

async fn get(path: &str) -> (StatusCode, Option<String>, String) {
    let web = WebConfig::new("https://rpaks.example.com", "rpak registry")
        .with_provider(WorkOsProvider::from_credentials("sk_test_1", "client_rpak"));
    let app = router(Arc::new(Registry {
        accounts: MemoryAccountStore::default(),
        site: MemorySiteStore::default(),
        web,
        reserved_names: Default::default(),
    }));
    let request = Request::get(path).body(Body::empty()).unwrap();
    let response = app.oneshot(request).await.unwrap();
    let location = response
        .headers()
        .get(header::LOCATION)
        .map(|value| value.to_str().unwrap().to_owned());
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, location, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn home_links_to_signing_in() {
    let (status, _, body) = get("/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("rpak registry"), "{body}");
    assert!(body.contains(r#"href="/login""#), "{body}");
}

#[tokio::test]
async fn signs_in_with_workos() {
    let (status, location, _) = get("/auth/workos/login").await;
    assert!(status.is_redirection(), "{status}");
    let location = location.unwrap();
    assert!(
        location.starts_with("https://api.workos.com/user_management/authorize?"),
        "{location}"
    );
    assert!(location.contains("client_id=client_rpak"), "{location}");
    assert!(
        location
            .contains("redirect_uri=https%3A%2F%2Frpaks.example.com%2Fauth%2Fworkos%2Fcallback"),
        "{location}"
    );
}
