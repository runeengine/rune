//! The pages for browsing mods, over the in-memory stores.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use jiff::Timestamp;
use registry_core::signin::{Authorization, BoxFuture, IdentityProvider, SignInError, SignedIn};
use registry_core::web::WebConfig;
use registry_core::{
    AccountDirectory, AccountStore, Identity, MemoryAccountStore, MemoryBlobStore, MemorySiteStore,
    UserId,
};
use rmod::{Checksum, ContentHash};
use rmod_registry::{MemoryPackageStore, PackageStore, Registry, Schemas, VersionRecord, router};
use semver::Version;
use std::sync::Arc;

type TestRegistry =
    Registry<MemoryAccountStore, MemorySiteStore, MemoryPackageStore, MemoryBlobStore>;

async fn registry() -> (Router, Arc<TestRegistry>) {
    let registry = Arc::new(Registry::new(
        MemoryAccountStore::new(),
        MemorySiteStore::new(),
        MemoryPackageStore::new(),
        MemoryBlobStore::new(),
    ));
    let identity = Identity {
        provider: "test".into(),
        subject: "alice".into(),
    };
    let now = Timestamp::now();
    let accounts = &registry.accounts;
    let alice = accounts.sign_in(identity, "alice".into(), now).await;
    let alice = alice.unwrap().id;
    accounts.create_scope("alice", &alice, now).await.unwrap();
    (router(registry.clone()), registry)
}

/// Publishes `name` at `version` as alice, straight to the store.
async fn publish(registry: &TestRegistry, name: &str, version: &str, extra: &str) {
    publish_with_schemas(registry, name, version, extra, Schemas::default()).await;
}

async fn publish_with_schemas(
    registry: &TestRegistry,
    name: &str,
    version: &str,
    extra: &str,
    schemas: Schemas,
) {
    let alice = registry
        .accounts
        .user_by_identity(&Identity {
            provider: "test".into(),
            subject: "alice".into(),
        })
        .await
        .unwrap()
        .unwrap();
    let manifest_toml = format!(
        "[mod]\nname = \"{name}\"\nversion = \"{version}\"\n\
         description = \"The {name} <mod>\"\nentry = \"mod.wasm\"\n{extra}"
    );
    let scope = registry.accounts.scope("alice").await.unwrap().unwrap().id;
    let record = VersionRecord {
        manifest: manifest_toml.parse().unwrap(),
        manifest_toml,
        checksum: Checksum::of(version.as_bytes()),
        content_hash: ContentHash::of_files([("rmod.toml", version.as_bytes())]),
        size: 2048,
        yanked: false,
        published_at: Timestamp::from_second(1_800_000_000).unwrap(),
        published_by: UserId(alice.id.0),
    };
    registry
        .packages
        .publish(record, schemas, &scope)
        .await
        .unwrap();
}

async fn get(app: &Router, path: &str) -> (StatusCode, String) {
    let request = Request::get(path).body(Body::empty()).unwrap();
    let response = tower::ServiceExt::oneshot(app.clone(), request)
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn lists_and_searches_mods() {
    let (app, registry) = registry().await;
    let (status, html) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("No mods are published yet."), "{html}");

    publish(&registry, "@alice/physics", "1.0.0", "").await;
    publish(&registry, "@alice/physics", "1.1.0", "").await;
    publish(&registry, "@alice/ui_kit", "0.1.0", "").await;

    let (status, html) = get(&app, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("2 mods"), "{html}");
    assert!(
        html.contains(r#"<a href="/mods/@alice/physics">"#),
        "{html}"
    );
    assert!(html.contains("1.1.0"), "{html}");
    // Descriptions are escaped.
    assert!(html.contains("The @alice/physics &lt;mod&gt;"), "{html}");
    // The header has the search box and a way to sign in.
    assert!(html.contains(r#"action="/mods""#), "{html}");
    assert!(html.contains(r#"href="/login""#), "{html}");

    let (_, html) = get(&app, "/mods?q=UI-k").await;
    assert!(html.contains("ui_kit"), "{html}");
    assert!(!html.contains("/mods/@alice/physics"), "{html}");

    let (_, html) = get(&app, "/mods?q=nothing").await;
    assert!(html.contains("No mod names contain"), "{html}");
}

#[tokio::test]
async fn pages_through_many_mods() {
    let (app, registry) = registry().await;
    for i in 0..25 {
        publish(&registry, &format!("@alice/mod{i:02}"), "1.0.0", "").await;
    }
    let (_, html) = get(&app, "/").await;
    assert!(html.contains("Page 1 of 2"), "{html}");
    assert!(html.contains("/mods/@alice/mod19"), "{html}");
    assert!(!html.contains("/mods/@alice/mod20"), "{html}");
    assert!(html.contains(r#"href="/mods?page=2""#), "{html}");

    let (_, html) = get(&app, "/mods?page=2").await;
    assert!(html.contains("/mods/@alice/mod24"), "{html}");
    assert!(!html.contains("/mods/@alice/mod19\""), "{html}");
}

#[tokio::test]
async fn shows_a_mod() {
    let (app, registry) = registry().await;
    publish(&registry, "@alice/math", "0.3.0", "").await;
    publish(
        &registry,
        "@alice/physics",
        "1.0.0",
        "\n[compat]\nsome = \"0.0.1\"\nother = \"2\"\n\n[dependencies]\nm = \"@alice/math@0.3\"\n",
    )
    .await;
    publish(&registry, "@alice/physics", "1.1.0", "").await;
    let scope = registry.accounts.scope("alice").await.unwrap().unwrap().id;
    registry
        .packages
        .set_yanked("@alice/physics", &Version::new(1, 1, 0), true, &scope)
        .await
        .unwrap();

    // The newest version that is not yanked.
    let (status, html) = get(&app, "/mods/@alice/physics").await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(
        html.contains("<title>@alice/physics 1.0.0 \u{b7} rmod registry</title>"),
        "{html}"
    );
    assert!(
        html.contains("physics = &quot;@alice/physics@1.0.0&quot;"),
        "{html}"
    );
    assert!(
        html.contains(r#"<a href="/mods/@alice/math">@alice/math</a>"#),
        "{html}"
    );
    assert!(html.contains("^0.3"), "{html}");
    assert!(
        html.contains("<code>other ^2</code>, <code>some ^0.0.1</code>"),
        "{html}"
    );
    assert!(html.contains("2.0 KiB"), "{html}");
    assert!(html.contains("members of <code>@alice</code>"), "{html}");
    assert!(html.contains(r#"href="/mods?q=%40alice%2F""#), "{html}");
    assert!(
        html.contains("/api/v1/mods/@alice/physics/1.0.0/download"),
        "{html}"
    );
    assert!(
        html.contains(r#"href="/mods/@alice/physics/1.1.0""#),
        "{html}"
    );
    assert!(!html.contains("This version is yanked"), "{html}");

    let (status, html) = get(&app, "/mods/@alice/physics/1.1.0").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("This version is yanked"), "{html}");
    assert!(html.contains("<p class=\"muted\">None.</p>"), "{html}");
}

#[tokio::test]
async fn missing_mods_and_versions() {
    let (app, registry) = registry().await;
    publish(&registry, "@alice/math", "0.3.0", "").await;
    for path in [
        "/mods/@alice/nothing",
        "/mods/@alice/Not%20A%20Name",
        "/mods/alice/math",
        "/mods/@alice/math/9.9.9",
        "/mods/@alice/math/latest",
    ] {
        let (status, html) = get(&app, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(html.contains("<h1>Not found</h1>"), "{path}: {html}");
        assert!(html.contains(r#"action="/mods""#), "{path}: {html}");
    }
}

/// A provider that everyone is alice at.
struct FakeProvider;

impl IdentityProvider for FakeProvider {
    fn name(&self) -> &str {
        "fake"
    }

    fn display_name(&self) -> &str {
        "Fake"
    }

    fn authorize(&self, _redirect_uri: &str, state: &str) -> Result<Authorization, SignInError> {
        Ok(Authorization {
            url: format!("https://provider.test/authorize?state={state}"),
            continuation: String::new(),
        })
    }

    fn finish<'a>(
        &'a self,
        _redirect_uri: &'a str,
        _code: &'a str,
        _continuation: &'a str,
    ) -> BoxFuture<'a, Result<SignedIn, SignInError>> {
        Box::pin(async {
            Ok(SignedIn {
                identity: Identity {
                    provider: "test".into(),
                    subject: "alice".into(),
                },
                suggested_login: None,
                email: None,
                provider_session: None,
            })
        })
    }
}

#[tokio::test]
async fn signs_in_only_the_browser_that_started() {
    let (_, registry) = registry().await;
    let mut registry = Arc::into_inner(registry).unwrap();
    registry.web = WebConfig::new("https://mods.test", "rmod registry").with_provider(FakeProvider);
    let app = router(Arc::new(registry));
    // The status, where it redirects to, and the first cookie it sets.
    let get = async |uri: &str, cookie: Option<&str>| {
        let mut request = Request::get(uri);
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        let request = request.body(Body::empty()).unwrap();
        let response = tower::ServiceExt::oneshot(app.clone(), request)
            .await
            .unwrap();
        let text = |name| {
            let value = response.headers().get(name)?;
            Some(value.to_str().unwrap().to_owned())
        };
        let cookie =
            text(header::SET_COOKIE).map(|cookie| cookie.split(';').next().unwrap().to_owned());
        (response.status(), text(header::LOCATION), cookie)
    };
    let start = async || {
        let (_, location, cookie) = get("/auth/fake/login", None).await;
        let location = location.unwrap();
        let (_, state) = location.split_once("state=").unwrap();
        (format!("/auth/fake/callback?code=x&state={state}"), cookie)
    };

    let (callback, cookie) = start().await;
    let (_, other_cookie) = start().await;
    for wrong in [None, other_cookie.as_deref()] {
        let (status, _, session) = get(&callback, wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(session, None);
    }
    let (_, location, session) = get(&callback, cookie.as_deref()).await;
    assert_eq!(location.as_deref(), Some("/account"));
    let (status, ..) = get("/account", session.as_deref()).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_mod_shows_its_config() {
    let (app, registry) = registry().await;
    let config = "[config]\nschema = \"config.schema.json\"\n";
    let schema = r##"{
        "properties": {
            "speed": { "type": "number", "maximum": 3, "default": 0.5, "description": "How <fast>" },
            "image": { "type": "string", "x-rmod-asset": "image", "x-rmod-project-only": true },
            "layers": { "additionalProperties": { "properties": { "depth": { "type": "integer" } } } }
        },
        "required": ["image"]
    }"##;
    let schemas = Schemas {
        config: Some(schema.to_owned()),
        ..Schemas::default()
    };
    publish_with_schemas(&registry, "@alice/ui", "1.0.0", config, schemas).await;
    publish(&registry, "@alice/ui", "1.1.0", "").await;

    let (_, html) = get(&app, "/mods/@alice/ui/1.0.0").await;
    for part in [
        "config/ui.toml",
        "How &lt;fast&gt;",
        "number, at most 3; <code>0.5</code> by default",
        "path of an asset (image); required; only the project decides it, not a mod",
        "<code>layers.&lt;name&gt;.depth</code>",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    let (_, html) = get(&app, "/mods/@alice/ui").await;
    assert!(!html.contains("<h2>Config</h2>"), "{html}");
}

#[tokio::test]
async fn a_mod_shows_its_components() {
    let (app, registry) = registry().await;
    let manifest = "[components.enemy]\nschema = \"enemy.json\"\nsignals.died = {}\n\
                    actions.hit.description = \"Hurts <it>\"\n\
                    [components.solid]\nschema = \"solid.json\"\n\
                    [actions.add]\ndescription = \"Adds a point\"\n";
    let enemy = r#"{ "properties": { "speed": { "type": "number", "default": 2 } } }"#;
    let schemas = Schemas {
        config: None,
        components: [("enemy", enemy), ("solid", "{}")]
            .map(|(name, schema)| (name.to_owned(), schema.to_owned()))
            .into(),
    };
    publish_with_schemas(&registry, "@alice/ui", "1.0.0", manifest, schemas).await;
    publish(&registry, "@alice/ui", "1.1.0", "").await;

    let (_, html) = get(&app, "/mods/@alice/ui/1.0.0").await;
    for part in [
        "<h2>Components</h2>",
        "<h3><code>enemy</code></h3>",
        "number; <code>2</code> by default",
        "<h3><code>solid</code></h3><p class=\"muted\">None.</p>",
        "<h4>Signals</h4><table><tr><td><code>died</code></td><td></td></tr></table>",
        "<h4>Actions</h4><table><tr><td><code>hit</code></td><td>Hurts &lt;it&gt;</td></tr></table>",
        "<table><tr><td><code>add</code></td><td>Adds a point</td></tr></table>",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
    // Not for the one that has none.
    assert_eq!(html.matches("<h4>").count(), 2, "{html}");
    assert!(!html.contains("<h2>Config</h2>"), "{html}");
    let (_, html) = get(&app, "/mods/@alice/ui").await;
    assert!(!html.contains("<h2>Components</h2>"), "{html}");
    assert!(!html.contains("<h2>Actions</h2>"), "{html}");
}
