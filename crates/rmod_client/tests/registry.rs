//! The client against a real registry server, over HTTP on a local port.

use registry_core::{
    AccountStore, Grant, Identity, MemoryAccountStore, MemoryBlobStore, MemorySiteStore,
    RegistryKind, issue_token,
};
use rmod::{Checksum, Package};
use rmod_api::{ErrorCode, Role, SearchQuery};
use rmod_client::{Client, Error};
use rmod_registry::{MemoryPackageStore, Registry, router};
use semver::Version;
use std::sync::Arc;

/// Starts a registry with in-memory stores on its own thread. Returns its URL and a token
/// of `alice` with every permission. There is also an account `bob`.
fn start_registry() -> (String, String) {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let registry = Registry::new(
                MemoryAccountStore::new(),
                MemorySiteStore::new(),
                MemoryPackageStore::new(),
                MemoryBlobStore::new(),
            );
            let now = jiff::Timestamp::now();
            let sign_in = |login: &str| {
                let identity = Identity {
                    provider: "test".into(),
                    subject: login.into(),
                };
                registry.accounts.sign_in(identity, login.into(), now)
            };
            let user = sign_in("alice").await.unwrap();
            sign_in("bob").await.unwrap();
            let (_, secret) = issue_token(
                &registry.site,
                &user.id,
                "test".into(),
                Grant::full(RegistryKind::Rmod),
                now,
                None,
            )
            .await
            .unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            sender.send((url, secret.as_str().to_owned())).unwrap();
            axum::serve(listener, router(Arc::new(registry)))
                .await
                .unwrap();
        });
    });
    receiver.recv().unwrap()
}

fn archive(name: &str, version: &str) -> Vec<u8> {
    let manifest =
        format!("[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"mod.wasm\"\n");
    Package::new(manifest, b"\0asm".to_vec())
        .unwrap()
        .to_archive()
}

#[test]
fn publish_then_fetch() {
    let (url, token) = start_registry();
    let client = Client::new(format!("{url}/")).with_token(token);

    assert_eq!(client.index("@alice/physics").unwrap(), None);
    assert_eq!(client.details("@alice/physics").unwrap(), None);

    let archive = archive("@alice/physics", "1.2.0");
    let err = client.publish(&archive).unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound), "{err}");
    client.create_scope("alice").unwrap();
    let published = client.publish(&archive).unwrap();
    assert_eq!(published.checksum, Checksum::of(&archive));

    let index = client.index("@alice/physics").unwrap().unwrap();
    let entry = &index.versions[0];
    assert_eq!(entry.version, Version::new(1, 2, 0));
    let downloaded = client
        .download("@alice/physics", &entry.version, &entry.checksum)
        .unwrap();
    assert_eq!(downloaded, archive);

    // A checksum that does not match is refused.
    let err = client
        .download("@alice/physics", &entry.version, &Checksum::of(b"other"))
        .unwrap_err();
    assert!(matches!(err, Error::ChecksumMismatch { .. }), "{err}");

    client.yank("@alice/physics", &entry.version).unwrap();
    assert!(client.index("@alice/physics").unwrap().unwrap().versions[0].yanked);
    client.unyank("@alice/physics", &entry.version).unwrap();

    assert_eq!(client.me().unwrap().login, "alice");

    let details = client.details("@alice/physics").unwrap().unwrap();
    assert_eq!(
        details.versions[0].published_by.as_ref().unwrap().login,
        "alice"
    );

    // Errors carry the registry's code.
    let err = client.publish(&archive).unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::VersionExists), "{err}");
    let err = client
        .download("@alice/physics", &Version::new(9, 0, 0), &entry.checksum)
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound), "{err}");
}

#[test]
fn search() {
    let (url, token) = start_registry();
    let client = Client::new(url).with_token(token);
    client.create_scope("alice").unwrap();
    client.publish(&archive("@alice/my_ui", "1.0.0")).unwrap();
    client.publish(&archive("@alice/physics", "1.2.0")).unwrap();

    let search = |q: Option<&str>, page| {
        let found = client
            .search(&SearchQuery {
                q: q.map(str::to_owned),
                page,
            })
            .unwrap();
        let names: Vec<_> = found.mods.into_iter().map(|hit| hit.name).collect();
        (names.join(" "), found.total)
    };
    assert_eq!(
        search(None, None),
        ("@alice/my_ui @alice/physics".into(), 2)
    );
    assert_eq!(search(Some("my-ui"), Some(1)), ("@alice/my_ui".into(), 1));
    assert_eq!(search(Some("ui"), Some(2)), (String::new(), 1));
    // Sent as one value, whatever is in it.
    assert_eq!(search(Some("ui&q=physics #"), None), (String::new(), 0));
}

#[test]
fn scopes() {
    let (url, token) = start_registry();
    let client = Client::new(url).with_token(token);
    assert_eq!(client.scope("acme").unwrap(), None);
    client.create_scope("acme").unwrap();
    let err = client.create_scope("acme").unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NameTaken), "{err}");

    let members = || {
        let scope = client.scope("acme").unwrap().unwrap();
        assert_eq!(scope.name, "acme");
        let members = scope.members.into_iter();
        let members: Vec<_> = members.map(|m| (m.login, m.role)).collect();
        members
    };
    let alice = ("alice".to_owned(), Role::Admin);
    let bob = |role| ("bob".to_owned(), role);
    assert_eq!(members(), std::slice::from_ref(&alice));
    client.add_members("acme", &["bob"], Role::Member).unwrap();
    assert_eq!(members(), [alice, bob(Role::Member)]);
    let err = client.remove_members("acme", &["alice"]).unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::BadRequest), "{err}");
    client.add_members("acme", &["bob"], Role::Admin).unwrap();
    client.remove_members("acme", &["alice"]).unwrap();
    assert_eq!(members(), [bob(Role::Admin)]);
    let err = client
        .add_members("acme", &["alice"], Role::Member)
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Forbidden), "{err}");
}

#[test]
fn changes_need_a_token() {
    let (url, _) = start_registry();
    let anonymous = Client::new(&url);
    let err = anonymous
        .publish(&archive("@alice/ui", "1.0.0"))
        .unwrap_err();
    assert!(matches!(err, Error::NoToken), "{err}");

    let wrong = Client::new(&url).with_token("rmod_wrong");
    let err = wrong.publish(&archive("@alice/ui", "1.0.0")).unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Unauthorized), "{err}");
    let err = wrong.me().unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Unauthorized), "{err}");
    assert!(matches!(anonymous.me(), Err(Error::NoToken)));
    let err = anonymous.create_scope("alice").unwrap_err();
    assert!(matches!(err, Error::NoToken), "{err}");

    // Names without a scope cannot be in a registry.
    for name in ["Not A Name", "ui", "@alice"] {
        let err = anonymous.index(name).unwrap_err();
        assert!(matches!(err, Error::InvalidName(_)), "{err}");
    }
    let err = anonymous.scope("@alice").unwrap_err();
    assert!(matches!(err, Error::InvalidScope(_)), "{err}");
}

#[test]
fn unreachable_registry() {
    // Nothing listens on port 9 (discard) on test machines.
    let err = Client::new("http://127.0.0.1:9")
        .index("@alice/ui")
        .unwrap_err();
    assert!(matches!(err, Error::Transport { .. }), "{err}");
}
