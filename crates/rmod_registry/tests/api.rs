//! The registry API over the in-memory stores, request by request.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use jiff::Timestamp;
use registry_core::{
    AccountStore, Grant, Identity, MemoryAccountStore, MemoryBlobStore, Scope, TokenSecret,
    issue_token,
};
use rmod::{Checksum, Package};
use rmod_api::{
    ErrorBody, ErrorCode, ModDetails, ModIndex, Owners, Published, SearchResults, paths,
};
use rmod_registry::{MemoryPackageStore, Registry, router};
use semver::Version;
use serde::de::DeserializeOwned;
use std::sync::Arc;

struct TestRegistry {
    app: Router,
    registry: Arc<Registry<MemoryAccountStore, MemoryPackageStore, MemoryBlobStore>>,
}

impl TestRegistry {
    fn new() -> Self {
        let registry = Arc::new(Registry::new(
            MemoryAccountStore::new(),
            MemoryPackageStore::new(),
            MemoryBlobStore::new(),
        ));
        Self {
            app: router(registry.clone()),
            registry,
        }
    }

    /// Creates an account and a token for it with `grant`.
    async fn token(&self, login: &str, grant: Grant) -> TokenSecret {
        let accounts = &self.registry.accounts;
        let now = Timestamp::now();
        let identity = Identity {
            provider: "test".into(),
            subject: login.into(),
        };
        let user = accounts.sign_in(identity, login.into(), now).await.unwrap();
        issue_token(accounts, &user.id, "test".into(), grant, now, None)
            .await
            .unwrap()
            .1
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        token: Option<&TokenSecret>,
        body: Vec<u8>,
    ) -> (StatusCode, Vec<u8>) {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {}", token.as_str()));
        }
        let response =
            tower::ServiceExt::oneshot(self.app.clone(), request.body(Body::from(body)).unwrap())
                .await
                .unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, body.to_vec())
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> T {
        let (status, body) = self.send(Method::GET, path, None, Vec::new()).await;
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        serde_json::from_slice(&body).unwrap()
    }

    async fn publish(&self, token: &TokenSecret, archive: Vec<u8>) -> (StatusCode, Vec<u8>) {
        self.send(Method::PUT, &paths::mods(), Some(token), archive)
            .await
    }
}

fn archive(name: &str, version: &str, dependencies: &str) -> Vec<u8> {
    let manifest = format!(
        "[mod]\nname = \"{name}\"\nversion = \"{version}\"\ndescription = \"{name} {version}\"\n\
         entry = \"{name}.wasm\"\n\n[compat]\nrune = \"0.0.1\"\n\n[dependencies]\n{dependencies}"
    );
    Package::new(manifest, format!("{name} {version}").into_bytes())
        .unwrap()
        .to_archive()
}

fn error_code(body: &[u8]) -> ErrorCode {
    serde_json::from_slice::<ErrorBody>(body).unwrap().code
}

#[tokio::test]
async fn publish_index_download_yank() {
    let registry = TestRegistry::new();
    let alice = registry.token("alice", Grant::full()).await;

    let math = archive("math", "0.3.0", "");
    let (status, body) = registry.publish(&alice, math.clone()).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let published: Published = serde_json::from_slice(&body).unwrap();
    assert_eq!(published.checksum, Checksum::of(&math));
    assert_eq!(
        published.content_hash,
        rmod::Package::from_archive(&math, Default::default())
            .unwrap()
            .content_hash()
    );

    let physics = archive("physics", "1.2.0", "math = \"0.3\"");
    assert_eq!(
        registry.publish(&alice, physics.clone()).await.0,
        StatusCode::OK
    );

    let index: ModIndex = registry.get(&paths::index("physics")).await;
    assert_eq!(index.versions.len(), 1);
    let entry = &index.versions[0];
    assert_eq!(entry.version, Version::new(1, 2, 0));
    assert_eq!(entry.checksum, Checksum::of(&physics));
    assert_eq!(
        entry.content_hash,
        rmod::Package::from_archive(&physics, Default::default())
            .unwrap()
            .content_hash()
    );
    assert_eq!(entry.dependencies["math"].to_string(), "^0.3");
    assert_eq!(entry.rune.as_ref().unwrap().to_string(), "^0.0.1");
    assert!(!entry.yanked);

    let (status, downloaded) = registry
        .send(
            Method::GET,
            &paths::download("physics", &Version::new(1, 2, 0)),
            None,
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(downloaded, physics);

    let v120 = Version::new(1, 2, 0);
    let (status, _) = registry
        .send(
            Method::PUT,
            &paths::yank("physics", &v120),
            Some(&alice),
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let index: ModIndex = registry.get(&paths::index("physics")).await;
    assert!(index.versions[0].yanked);
    // Yanked versions can still be downloaded.
    let (status, _) = registry
        .send(
            Method::GET,
            &paths::download("physics", &v120),
            None,
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = registry
        .send(
            Method::PUT,
            &paths::unyank("physics", &v120),
            Some(&alice),
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    registry
        .publish(&alice, archive("physics", "1.3.0", ""))
        .await;
    let details: ModDetails = registry.get(&paths::mod_details("physics")).await;
    assert_eq!(details.description.as_deref(), Some("physics 1.3.0"));
    assert_eq!(details.owners[0].login, "alice");
    let versions: Vec<_> = details
        .versions
        .iter()
        .map(|v| v.version.to_string())
        .collect();
    assert_eq!(versions, ["1.3.0", "1.2.0"]);
    assert_eq!(details.versions[1].published_by.login, "alice");
    assert_eq!(details.versions[1].size, physics.len() as u64);
}

#[tokio::test]
async fn publishing_is_checked() {
    let registry = TestRegistry::new();
    let alice = registry.token("alice", Grant::full()).await;
    let bob = registry.token("bob", Grant::full()).await;
    let update_only = registry
        .token(
            "carol",
            Grant {
                scopes: [Scope::PublishUpdate].into(),
                packages: None,
            },
        )
        .await;
    registry.publish(&alice, archive("ui", "1.0.0", "")).await;
    let (status, body) = registry
        .publish(&alice, archive("@alice/ui", "1.0.0", ""))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(String::from_utf8_lossy(&body).contains("scope"));

    // No token, or an unknown one.
    let (status, body) = registry
        .send(
            Method::PUT,
            &paths::mods(),
            None,
            archive("ui", "1.1.0", ""),
        )
        .await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized)
    );
    let (status, _) = registry
        .publish(&TokenSecret::generate(), archive("ui", "1.1.0", ""))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Not an owner, or a token without the scope.
    let (status, body) = registry.publish(&bob, archive("ui", "1.1.0", "")).await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::FORBIDDEN, ErrorCode::Forbidden)
    );
    let (status, _) = registry
        .publish(&update_only, archive("new_mod", "1.0.0", ""))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = registry
        .send(
            Method::PUT,
            &paths::yank("ui", &Version::new(1, 0, 0)),
            Some(&bob),
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Versions are never replaced, even with other build metadata.
    for version in ["1.0.0", "1.0.0+rebuild"] {
        let (status, body) = registry.publish(&alice, archive("ui", version, "")).await;
        assert_eq!(
            (status, error_code(&body)),
            (StatusCode::CONFLICT, ErrorCode::VersionExists)
        );
    }

    // Names differing only in `-` and `_` cannot both exist.
    registry
        .publish(&alice, archive("my_ui", "1.0.0", ""))
        .await;
    let (status, body) = registry.publish(&bob, archive("my-ui", "1.0.0", "")).await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::CONFLICT, ErrorCode::NameTaken)
    );

    // Dependencies must be published here.
    let (status, body) = registry
        .publish(&alice, archive("app", "1.0.0", "missing = \"1\""))
        .await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::BAD_REQUEST, ErrorCode::InvalidPackage)
    );

    // Not an archive.
    let (status, body) = registry.publish(&alice, b"not an archive".to_vec()).await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::BAD_REQUEST, ErrorCode::InvalidPackage)
    );
}

#[tokio::test]
async fn missing_things_are_not_found() {
    let registry = TestRegistry::new();
    let alice = registry.token("alice", Grant::full()).await;
    registry.publish(&alice, archive("ui", "1.0.0", "")).await;

    for path in [
        paths::index("nothing"),
        paths::index("Not-A-Name"),
        paths::mod_details("nothing"),
        paths::owners("nothing"),
        paths::download("ui", &Version::new(2, 0, 0)),
    ] {
        let (status, body) = registry.send(Method::GET, &path, None, Vec::new()).await;
        assert_eq!(
            (status, error_code(&body)),
            (StatusCode::NOT_FOUND, ErrorCode::NotFound),
            "{path}"
        );
    }
    let (status, body) = registry
        .send(
            Method::GET,
            "/api/v1/mods/ui/not-a-version/download",
            None,
            Vec::new(),
        )
        .await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::BAD_REQUEST, ErrorCode::BadRequest)
    );
}

#[tokio::test]
async fn search() {
    let registry = TestRegistry::new();
    let alice = registry.token("alice", Grant::full()).await;
    for version in ["1.0.0", "1.1.0"] {
        registry
            .publish(&alice, archive("my_ui", version, ""))
            .await;
        registry
            .publish(&alice, archive("old_ui", version, ""))
            .await;
    }
    for n in 0..20 {
        let name = format!("tool_{n:02}");
        registry.publish(&alice, archive(&name, "1.0.0", "")).await;
    }
    // The newest version of `my_ui` is yanked, and every version of `old_ui`.
    for (name, minor) in [("my_ui", 1), ("old_ui", 0), ("old_ui", 1)] {
        let path = paths::yank(name, &Version::new(1, minor, 0));
        let (status, _) = registry
            .send(Method::PUT, &path, Some(&alice), Vec::new())
            .await;
        assert_eq!(status, StatusCode::OK);
    }

    let found: SearchResults = registry.get("/api/v1/mods?q=UI").await;
    assert_eq!(found.total, 2);
    assert_eq!(found.mods[0].name, "my_ui");
    assert_eq!(found.mods[0].newest_version, Version::new(1, 0, 0));
    assert_eq!(found.mods[0].description.as_deref(), Some("my_ui 1.0.0"));
    assert_eq!(found.mods[1].name, "old_ui");
    assert_eq!(found.mods[1].newest_version, Version::new(1, 1, 0));

    // Every mod, a page at a time.
    for (path, listed) in [
        ("/api/v1/mods", 20),
        ("/api/v1/mods?page=1", 20),
        ("/api/v1/mods?q=&page=2", 2),
        ("/api/v1/mods?page=3", 0),
    ] {
        let found: SearchResults = registry.get(path).await;
        assert_eq!((found.mods.len(), found.total), (listed, 22), "{path}");
    }

    let (status, body) = registry
        .send(Method::GET, "/api/v1/mods?page=first", None, Vec::new())
        .await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::BAD_REQUEST, ErrorCode::BadRequest)
    );
}

#[tokio::test]
async fn owners_are_changed_by_owners() {
    let registry = TestRegistry::new();
    let alice = registry.token("alice", Grant::full()).await;
    let bob = registry.token("bob", Grant::full()).await;
    let no_owners = Grant {
        scopes: [Scope::PublishNew, Scope::PublishUpdate, Scope::Yank].into(),
        packages: None,
    };
    let publish_only = registry.token("carol", no_owners).await;
    registry.publish(&alice, archive("ui", "1.0.0", "")).await;
    registry
        .publish(&publish_only, archive("sound", "1.0.0", ""))
        .await;

    let change = async |method: Method, name: &str, token: Option<&TokenSecret>, body: &str| {
        let (status, body) = registry
            .send(method, &paths::owners(name), token, body.into())
            .await;
        if status == StatusCode::OK {
            Ok(())
        } else {
            Err((status, error_code(&body)))
        }
    };
    let owners = async || {
        let owners: Owners = registry.get(&paths::owners("ui")).await;
        let logins: Vec<_> = owners.users.into_iter().map(|user| user.login).collect();
        logins.join(" ")
    };
    let add_bob = r#"{"logins":["bob"]}"#;
    let remove_alice = r#"{"logins":["alice"]}"#;
    let forbidden = Err((StatusCode::FORBIDDEN, ErrorCode::Forbidden));
    let bad_request = Err((StatusCode::BAD_REQUEST, ErrorCode::BadRequest));

    // Only owners change owners, with a token that allows it.
    for method in [Method::PUT, Method::DELETE] {
        assert_eq!(
            change(method.clone(), "ui", None, add_bob).await,
            Err((StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized))
        );
        assert_eq!(
            change(method.clone(), "ui", Some(&bob), add_bob).await,
            forbidden
        );
        assert_eq!(
            change(method.clone(), "sound", Some(&publish_only), add_bob).await,
            forbidden
        );
        assert_eq!(
            change(method.clone(), "nothing", Some(&alice), add_bob).await,
            Err((StatusCode::NOT_FOUND, ErrorCode::NotFound))
        );
        // Nothing changes when any login is unknown.
        for body in [
            "",
            "{}",
            r#"{"logins":[]}"#,
            r#"{"logins":["bob","nobody"]}"#,
        ] {
            assert_eq!(
                change(method.clone(), "ui", Some(&alice), body).await,
                bad_request,
                "{method} {body}"
            );
        }
    }
    assert_eq!(owners().await, "alice");

    // A mod keeps an owner, or anyone could publish it as new.
    assert_eq!(
        change(Method::DELETE, "ui", Some(&alice), remove_alice).await,
        bad_request
    );
    assert_eq!(
        change(Method::PUT, "ui", Some(&alice), add_bob).await,
        Ok(())
    );
    assert_eq!(owners().await, "alice bob");

    // The new owner can publish, and remove the first, who no longer can.
    let (status, _) = registry.publish(&bob, archive("ui", "1.1.0", "")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        change(Method::DELETE, "ui", Some(&bob), remove_alice).await,
        Ok(())
    );
    assert_eq!(owners().await, "bob");
    let (status, _) = registry.publish(&alice, archive("ui", "1.2.0", "")).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
