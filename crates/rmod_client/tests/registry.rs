//! The client against a real registry server, over HTTP on a local port.

use registry_core::{
    AccountStore, Grant, Identity, MemoryAccountStore, MemoryBlobStore, issue_token,
};
use rmod::{Checksum, Package};
use rmod_api::ErrorCode;
use rmod_client::{Client, Error};
use rmod_registry::{MemoryPackageStore, Registry, router};
use semver::Version;
use std::sync::Arc;

/// Starts a registry with in-memory stores on its own thread. Returns its URL and a token
/// with every permission.
fn start_registry() -> (String, String) {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let registry = Registry::new(
                MemoryAccountStore::new(),
                MemoryPackageStore::new(),
                MemoryBlobStore::new(),
            );
            let now = jiff::Timestamp::now();
            let identity = Identity {
                provider: "test".into(),
                subject: "alice".into(),
            };
            let user = registry
                .accounts
                .sign_in(identity, "alice".into(), now)
                .await
                .unwrap();
            let (_, secret) = issue_token(
                &registry.accounts,
                &user.id,
                "test".into(),
                Grant::full(),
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
        format!("[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"{name}.wasm\"\n");
    Package::new(manifest, b"\0asm".to_vec())
        .unwrap()
        .to_archive()
}

#[test]
fn publish_then_fetch() {
    let (url, token) = start_registry();
    let client = Client::new(format!("{url}/")).with_token(token);

    assert_eq!(client.index("physics").unwrap(), None);
    assert_eq!(client.details("physics").unwrap(), None);

    let archive = archive("physics", "1.2.0");
    let published = client.publish(&archive).unwrap();
    assert_eq!(published.checksum, Checksum::of(&archive));

    let index = client.index("physics").unwrap().unwrap();
    let entry = &index.versions[0];
    assert_eq!(entry.version, Version::new(1, 2, 0));
    let downloaded = client
        .download("physics", &entry.version, &entry.checksum)
        .unwrap();
    assert_eq!(downloaded, archive);

    // A checksum that does not match is refused.
    let err = client
        .download("physics", &entry.version, &Checksum::of(b"other"))
        .unwrap_err();
    assert!(matches!(err, Error::ChecksumMismatch { .. }), "{err}");

    client.yank("physics", &entry.version).unwrap();
    assert!(client.index("physics").unwrap().unwrap().versions[0].yanked);
    client.unyank("physics", &entry.version).unwrap();

    assert_eq!(client.me().unwrap().login, "alice");

    let details = client.details("physics").unwrap().unwrap();
    assert_eq!(details.owners[0].login, "alice");

    // Errors carry the registry's code.
    let err = client.publish(&archive).unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::VersionExists), "{err}");
    let err = client
        .download("physics", &Version::new(9, 0, 0), &entry.checksum)
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound), "{err}");
}

#[test]
fn changes_need_a_token() {
    let (url, _) = start_registry();
    let anonymous = Client::new(&url);
    let err = anonymous.publish(&archive("ui", "1.0.0")).unwrap_err();
    assert!(matches!(err, Error::NoToken), "{err}");

    let wrong = Client::new(&url).with_token("rune_wrong");
    let err = wrong.publish(&archive("ui", "1.0.0")).unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Unauthorized), "{err}");
    let err = wrong.me().unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Unauthorized), "{err}");
    assert!(matches!(anonymous.me(), Err(Error::NoToken)));

    let err = anonymous.index("Not A Name").unwrap_err();
    assert!(matches!(err, Error::InvalidName(_)), "{err}");
}

#[test]
fn unreachable_registry() {
    // Nothing listens on port 9 (discard) on test machines.
    let err = Client::new("http://127.0.0.1:9").index("ui").unwrap_err();
    assert!(matches!(err, Error::Transport { .. }), "{err}");
}
