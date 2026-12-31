//! The registry API over the in-memory stores, request by request.

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use jiff::Timestamp;
use registry_core::{
    AccountStore, Grant, Identity, MemoryAccountStore, MemoryBlobStore, Permission, ScopeRole,
    TokenSecret, UserId, issue_token,
};
use rmod::{Checksum, Package};
use rmod_api::{
    ErrorBody, ErrorCode, Member, ModDetails, ModIndex, Published, Role, ScopeDetails,
    SearchResults, paths,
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

    async fn id(&self, login: &str) -> UserId {
        let user = self.registry.accounts.user_by_login(login).await;
        user.unwrap().unwrap().id
    }

    /// Makes the scope `name`, with the account `login` as its admin.
    async fn scope(&self, name: &str, login: &str) {
        let creator = self.id(login).await;
        let accounts = &self.registry.accounts;
        let created = accounts.create_scope(name, &creator, Timestamp::now());
        created.await.unwrap();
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
         entry = \"mod.wasm\"\n\n[compat]\nrune = \"0.0.1\"\n\n[dependencies]\n{dependencies}"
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
    registry.scope("alice", "alice").await;

    let math = archive("@alice/math", "0.3.0", "");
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

    let physics = archive("@alice/physics", "1.2.0", "m = \"@alice/math@0.3\"");
    assert_eq!(
        registry.publish(&alice, physics.clone()).await.0,
        StatusCode::OK
    );

    let index: ModIndex = registry.get(&paths::index("@alice/physics")).await;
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
    assert_eq!(entry.dependencies["@alice/math"].to_string(), "^0.3");
    assert_eq!(
        rune_manifest::rune_versions(&entry.compat)
            .unwrap()
            .unwrap()
            .to_string(),
        "^0.0.1"
    );
    assert!(!entry.yanked);

    let (status, downloaded) = registry
        .send(
            Method::GET,
            &paths::download("@alice/physics", &Version::new(1, 2, 0)),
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
            &paths::yank("@alice/physics", &v120),
            Some(&alice),
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let index: ModIndex = registry.get(&paths::index("@alice/physics")).await;
    assert!(index.versions[0].yanked);
    // Yanked versions can still be downloaded.
    let (status, _) = registry
        .send(
            Method::GET,
            &paths::download("@alice/physics", &v120),
            None,
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = registry
        .send(
            Method::PUT,
            &paths::unyank("@alice/physics", &v120),
            Some(&alice),
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    registry
        .publish(&alice, archive("@alice/physics", "1.3.0", ""))
        .await;
    let details: ModDetails = registry.get(&paths::mod_details("@alice/physics")).await;
    assert_eq!(details.description.as_deref(), Some("@alice/physics 1.3.0"));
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
                permissions: [Permission::PublishUpdate].into(),
                packages: None,
            },
        )
        .await;
    registry.scope("alice", "alice").await;
    let carol = registry.id("carol").await;
    let accounts = &registry.registry.accounts;
    accounts
        .add_scope_members("alice", &[carol], ScopeRole::Member)
        .await
        .unwrap();
    registry
        .publish(&alice, archive("@alice/ui", "1.0.0", ""))
        .await;

    // Mods are in a scope, which is there already.
    let (status, body) = registry.publish(&alice, archive("ui", "1.0.0", "")).await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::BAD_REQUEST, ErrorCode::InvalidPackage)
    );
    assert!(String::from_utf8_lossy(&body).contains("`@alice/ui`"));
    let (status, body) = registry
        .publish(&alice, archive("@acme/ui", "1.0.0", ""))
        .await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::NOT_FOUND, ErrorCode::NotFound)
    );

    // No token, or an unknown one.
    let (status, body) = registry
        .send(
            Method::PUT,
            &paths::mods(),
            None,
            archive("@alice/ui", "1.1.0", ""),
        )
        .await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized)
    );
    let (status, _) = registry
        .publish(&TokenSecret::generate(), archive("@alice/ui", "1.1.0", ""))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Not a member of the scope, or a token without the permission.
    let (status, body) = registry
        .publish(&bob, archive("@alice/ui", "1.1.0", ""))
        .await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::FORBIDDEN, ErrorCode::Forbidden)
    );
    let (status, _) = registry
        .publish(&update_only, archive("@alice/new_mod", "1.0.0", ""))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = registry
        .publish(&update_only, archive("@alice/ui", "0.9.0", ""))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = registry
        .send(
            Method::PUT,
            &paths::yank("@alice/ui", &Version::new(1, 0, 0)),
            Some(&bob),
            Vec::new(),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Versions are never replaced, even with other build metadata.
    for version in ["1.0.0", "1.0.0+rebuild"] {
        let (status, body) = registry
            .publish(&alice, archive("@alice/ui", version, ""))
            .await;
        assert_eq!(
            (status, error_code(&body)),
            (StatusCode::CONFLICT, ErrorCode::VersionExists)
        );
    }

    // Names differing only in `-` and `_` cannot both exist in a scope, but can in two.
    registry
        .publish(&alice, archive("@alice/my_ui", "1.0.0", ""))
        .await;
    let (status, body) = registry
        .publish(&alice, archive("@alice/my-ui", "1.0.0", ""))
        .await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::CONFLICT, ErrorCode::NameTaken)
    );
    registry.scope("bob", "bob").await;
    let (status, _) = registry
        .publish(&bob, archive("@bob/my-ui", "1.0.0", ""))
        .await;
    assert_eq!(status, StatusCode::OK);

    // Dependencies must be published here.
    let (status, body) = registry
        .publish(
            &alice,
            archive("@alice/app", "1.0.0", "missing = \"@alice/missing@1\""),
        )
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
    registry.scope("alice", "alice").await;
    registry
        .publish(&alice, archive("@alice/ui", "1.0.0", ""))
        .await;

    for path in [
        paths::index("@alice/nothing"),
        paths::index("@alice/Not-A-Name"),
        // Two segments, but not of a mod in a scope.
        paths::index("alice/ui"),
        paths::mod_details("@alice/nothing"),
        paths::scope("nothing"),
        paths::scope("@alice"),
        paths::download("@alice/ui", &Version::new(2, 0, 0)),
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
            "/api/v1/mods/@alice/ui/not-a-version/download",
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
    registry.scope("alice", "alice").await;
    for version in ["1.0.0", "1.1.0"] {
        registry
            .publish(&alice, archive("@alice/my_ui", version, ""))
            .await;
        registry
            .publish(&alice, archive("@alice/old_ui", version, ""))
            .await;
    }
    for n in 0..20 {
        let name = format!("@alice/tool_{n:02}");
        registry.publish(&alice, archive(&name, "1.0.0", "")).await;
    }
    // The newest version of `my_ui` is yanked, and every version of `old_ui`.
    for (name, minor) in [
        ("@alice/my_ui", 1),
        ("@alice/old_ui", 0),
        ("@alice/old_ui", 1),
    ] {
        let path = paths::yank(name, &Version::new(1, minor, 0));
        let (status, _) = registry
            .send(Method::PUT, &path, Some(&alice), Vec::new())
            .await;
        assert_eq!(status, StatusCode::OK);
    }

    let found: SearchResults = registry.get("/api/v1/mods?q=UI").await;
    assert_eq!(found.total, 2);
    assert_eq!(found.mods[0].name, "@alice/my_ui");
    assert_eq!(found.mods[0].newest_version, Version::new(1, 0, 0));
    assert_eq!(
        found.mods[0].description.as_deref(),
        Some("@alice/my_ui 1.0.0")
    );
    assert_eq!(found.mods[1].name, "@alice/old_ui");
    assert_eq!(found.mods[1].newest_version, Version::new(1, 1, 0));

    // The mods of a scope.
    let found: SearchResults = registry.get("/api/v1/mods?q=@alice/my").await;
    assert_eq!(found.total, 1);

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
async fn scopes_are_created_once_and_not_with_names_of_others() {
    let registry = TestRegistry::new();
    let alice = registry.token("alice", Grant::full()).await;
    let bob = registry.token("bob", Grant::full()).await;
    let no_scopes = Grant {
        permissions: [Permission::PublishNew].into(),
        packages: None,
    };
    let publish_only = registry.token("carol", no_scopes).await;

    let create = async |name: &str, token: Option<&TokenSecret>| {
        let (status, body) = registry
            .send(Method::PUT, &paths::scope(name), token, Vec::new())
            .await;
        match status {
            StatusCode::OK => Ok(()),
            _ => Err((status, error_code(&body))),
        }
    };
    let taken = Err((StatusCode::CONFLICT, ErrorCode::NameTaken));
    assert_eq!(
        create("alice", None).await,
        Err((StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized))
    );
    assert_eq!(
        create("carol", Some(&publish_only)).await,
        Err((StatusCode::FORBIDDEN, ErrorCode::Forbidden))
    );
    for name in ["@alice", "Acme", "a--b"] {
        assert_eq!(
            create(name, Some(&alice)).await,
            Err((StatusCode::BAD_REQUEST, ErrorCode::BadRequest))
        );
    }
    // Someone else's login, and reserved names.
    for name in ["bob", "rune", "core"] {
        assert_eq!(create(name, Some(&alice)).await, taken, "{name}");
    }
    assert_eq!(create("alice", Some(&alice)).await, Ok(()));
    assert_eq!(create("acme", Some(&alice)).await, Ok(()));
    for token in [&alice, &bob] {
        assert_eq!(create("acme", Some(token)).await, taken);
    }
    let scope: ScopeDetails = registry.get(&paths::scope("acme")).await;
    assert_eq!(scope.name, "acme");
    let admin = Member {
        login: "alice".into(),
        role: Role::Admin,
    };
    assert_eq!(scope.members, [admin]);
}

#[tokio::test]
async fn members_are_changed_by_admins() {
    let registry = TestRegistry::new();
    let alice = registry.token("alice", Grant::full()).await;
    let bob = registry.token("bob", Grant::full()).await;
    let no_scopes = Grant {
        permissions: [
            Permission::PublishNew,
            Permission::PublishUpdate,
            Permission::Yank,
        ]
        .into(),
        packages: None,
    };
    let publish_only = registry.token("carol", no_scopes).await;
    registry.scope("acme", "alice").await;
    registry.scope("carol", "carol").await;

    let change = async |method: Method, scope: &str, token: Option<&TokenSecret>, body: &str| {
        let (status, body) = registry
            .send(method, &paths::scope_members(scope), token, body.into())
            .await;
        if status == StatusCode::OK {
            Ok(())
        } else {
            Err((status, error_code(&body)))
        }
    };
    let members = async || {
        let scope: ScopeDetails = registry.get(&paths::scope("acme")).await;
        let members = scope.members.into_iter();
        let members: Vec<_> = members
            .map(|m| format!("{}:{:?}", m.login, m.role))
            .collect();
        members.join(" ")
    };
    let publish = async |token: &TokenSecret, version: &str| {
        let archive = archive("@acme/ui", version, "");
        registry.publish(token, archive).await.0
    };
    let bob_only = r#"{"logins":["bob"]}"#;
    let bob_admin = r#"{"logins":["bob"],"role":"admin"}"#;
    let alice_only = r#"{"logins":["alice"]}"#;
    let forbidden = Err((StatusCode::FORBIDDEN, ErrorCode::Forbidden));
    let bad_request = Err((StatusCode::BAD_REQUEST, ErrorCode::BadRequest));

    // Only admins change members, with a token that allows it.
    for method in [Method::PUT, Method::DELETE] {
        assert_eq!(
            change(method.clone(), "acme", None, bob_only).await,
            Err((StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized))
        );
        assert_eq!(
            change(method.clone(), "acme", Some(&bob), bob_only).await,
            forbidden
        );
        assert_eq!(
            change(method.clone(), "carol", Some(&publish_only), bob_only).await,
            forbidden
        );
        assert_eq!(
            change(method.clone(), "nothing", Some(&alice), bob_only).await,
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
                change(method.clone(), "acme", Some(&alice), body).await,
                bad_request,
                "{method} {body}"
            );
        }
    }
    assert_eq!(members().await, "alice:Admin");
    assert_eq!(publish(&bob, "1.0.0").await, StatusCode::FORBIDDEN);

    // A member publishes and yanks, but does not choose members.
    assert_eq!(
        change(Method::PUT, "acme", Some(&alice), bob_only).await,
        Ok(())
    );
    assert_eq!(members().await, "alice:Admin bob:Member");
    assert_eq!(publish(&bob, "1.0.0").await, StatusCode::OK);
    let yank = paths::yank("@acme/ui", &Version::new(1, 0, 0));
    let (status, _) = registry
        .send(Method::PUT, &yank, Some(&bob), Vec::new())
        .await;
    assert_eq!(status, StatusCode::OK);
    for (method, body) in [(Method::PUT, bob_admin), (Method::DELETE, alice_only)] {
        assert_eq!(change(method, "acme", Some(&bob), body).await, forbidden);
    }

    // A scope keeps an admin: members do not count.
    assert_eq!(
        change(Method::DELETE, "acme", Some(&alice), alice_only).await,
        bad_request
    );
    assert_eq!(
        change(Method::PUT, "acme", Some(&alice), bob_admin).await,
        Ok(())
    );
    // The new admin can remove the first, who can no longer publish.
    assert_eq!(
        change(Method::DELETE, "acme", Some(&bob), alice_only).await,
        Ok(())
    );
    assert_eq!(members().await, "bob:Admin");
    assert_eq!(publish(&alice, "1.1.0").await, StatusCode::FORBIDDEN);
    let (status, _) = registry
        .send(Method::PUT, &yank, Some(&alice), Vec::new())
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn tokens_for_some_mods_do_not_manage_scopes() {
    let registry = TestRegistry::new();
    let limited = Grant {
        packages: Some(["@alice/ui".to_owned()].into()),
        ..Grant::full()
    };
    let alice = registry.token("alice", limited).await;
    registry.scope("alice", "alice").await;
    let publish = async |name: &str| {
        let archive = archive(name, "1.0.0", "");
        registry.publish(&alice, archive).await.0
    };
    assert_eq!(publish("@alice/ui").await, StatusCode::OK);
    assert_eq!(publish("@alice/physics").await, StatusCode::FORBIDDEN);
    let (status, _) = registry
        .send(Method::PUT, &paths::scope("acme"), Some(&alice), Vec::new())
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn schemas_of_configs_are_checked() {
    let registry = TestRegistry::new();
    let alice = registry.token("alice", Grant::full()).await;
    registry.scope("alice", "alice").await;
    let archive = |schema: &str| {
        let manifest = "[mod]\nname = \"@alice/ui\"\nversion = \"1.0.0\"\nentry = \"ui.wasm\"\n\n\
                        [config]\nschema = \"config.schema.json\"\n";
        let files = [
            ("rmod.toml", manifest),
            ("ui.wasm", "component"),
            ("config.schema.json", schema),
        ];
        let files = files.map(|(path, data)| (path.to_owned(), data.as_bytes().to_vec()));
        Package::from_files(files.into()).unwrap().to_archive()
    };

    let schema = r#"{
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": { "a": { "$ref": "REF" } },
        "$defs": { "a": { "type": "string" } }
    }"#;
    let remote = schema.replace("REF", "https://example.com/a.json");
    let (status, body) = registry.publish(&alice, archive(&remote)).await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::BAD_REQUEST, ErrorCode::InvalidPackage)
    );
    let body = String::from_utf8_lossy(&body);
    assert!(body.contains("invalid config schema"), "{body}");

    let local = schema.replace("REF", "#/$defs/a");
    let (status, body) = registry.publish(&alice, archive(&local)).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
}

#[tokio::test]
async fn versions_of_rune_are_checked_and_those_of_other_runtimes_are_not() {
    let registry = TestRegistry::new();
    let alice = registry.token("alice", Grant::full()).await;
    registry.scope("alice", "alice").await;
    let archive = |compat: &str| {
        let manifest = format!(
            "[mod]\nname = \"@alice/ui\"\nversion = \"1.0.0\"\nentry = \"ui.wasm\"\n\n\
             [compat]\n{compat}\n"
        );
        let package = Package::new(manifest, b"component".to_vec());
        package.unwrap().to_archive()
    };
    let (status, body) = registry.publish(&alice, archive("rune = \"new\"")).await;
    assert_eq!(
        (status, error_code(&body)),
        (StatusCode::BAD_REQUEST, ErrorCode::InvalidPackage)
    );
    let (status, body) = registry
        .publish(&alice, archive("other = \"stone age\""))
        .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
}
