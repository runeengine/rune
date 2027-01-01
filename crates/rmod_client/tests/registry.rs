//! The client against a real registry server, over HTTP on a local port.

use registry_core::{
    AccountStore, Grant, Identity, MemoryAccountStore, MemoryBlobStore, MemorySiteStore, TokenKind,
    issue_token,
};
use rmod::{Checksum, Package};
use rmod_api::{ErrorCode, Role, SearchQuery, TokenExchange, TokenRequest};
use rmod_client::{Client, Error};
use rmod_registry::{MemoryPackageStore, Registry, router};
use semver::Version;
use std::sync::Arc;

/// Starts a registry with in-memory stores on its own thread. Returns its URL and, of `alice`, a
/// token for the registry and one to manage scopes. There is also an account `bob`.
fn start_registry() -> (String, [String; 2]) {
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
            let token = async |kind| {
                let grant = Grant::full(kind);
                let issued = issue_token(&registry.site, &user.id, "test".into(), grant, now, None);
                issued.await.unwrap().1.as_str().to_owned()
            };
            let tokens = [
                token(TokenKind::Rmod).await,
                token(TokenKind::Account).await,
            ];
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            sender.send((url, tokens)).unwrap();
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
    let (url, [token, account_token]) = start_registry();
    let client = Client::new(format!("{url}/")).with_token(token);
    assert_eq!(client.accounts_url().unwrap(), url);
    let scopes = Client::new(&url).with_token(account_token);

    assert_eq!(client.index("@alice/physics").unwrap(), None);
    assert_eq!(client.details("@alice/physics").unwrap(), None);

    let archive = archive("@alice/physics", "1.2.0");
    let err = client.publish(&archive).unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::NotFound), "{err}");
    let err = client.create_scope("alice").unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::Unauthorized), "{err}");
    scopes.create_scope("alice").unwrap();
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
    let (url, [token, account_token]) = start_registry();
    let client = Client::new(&url).with_token(token);
    let scopes = Client::new(url).with_token(account_token);
    scopes.create_scope("alice").unwrap();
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
    let (url, [_, token]) = start_registry();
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
fn asks_for_a_token_in_the_browser() {
    let (url, _) = start_registry();
    let client = Client::new(&url);
    let request = TokenRequest {
        port: 4567,
        state: "s-1".into(),
        code_challenge: "c_2".into(),
        name: "scribe on Alice & Bob's".into(),
        permissions: "publish_new yank".into(),
    };
    assert_eq!(
        client.token_request_url(&request),
        format!(
            "{url}/account/tokens/request?port=4567&state=s%2D1&code_challenge=c%5F2\
             &name=scribe%20on%20Alice%20%26%20Bob%27s&permissions=publish%5Fnew%20yank"
        )
    );
    let exchange = TokenExchange {
        code: "unknown".into(),
        code_verifier: "verifier".into(),
    };
    let err = client.exchange_token(&exchange).unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::BadRequest), "{err}");
    assert!(err.to_string().contains("works once"), "{err}");
}

/// Answers every request with `status` and `body`, for `requests` requests.
fn answering(status: u16, body: &'static str, requests: usize) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for _ in 0..requests {
            let mut stream = listener.accept().unwrap().0;
            let _ = stream.read(&mut [0; 4096]);
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Status\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            );
        }
    });
    url
}

#[test]
fn accounts_servers() {
    let accounts_url = |status, body| {
        let url = answering(status, body, 1);
        (Client::new(&url).accounts_url(), url)
    };
    // One that names no other server keeps its own.
    let (found, url) = accounts_url(200, "{}");
    assert_eq!(found.unwrap(), url);
    let (found, _) = accounts_url(200, r#"{"accounts_server":"https://accounts.test/"}"#);
    assert_eq!(found.unwrap(), "https://accounts.test");
    let (found, _) = accounts_url(200, r#"{"accounts_server":"ftp://accounts.test"}"#);
    assert!(matches!(found, Err(Error::InvalidResponse { .. })));
    let (found, _) = accounts_url(503, "");
    assert!(matches!(found, Err(Error::Api { status: 503, .. })));
}

#[test]
fn unreachable_registry() {
    // Nothing listens on port 9 (discard) on test machines.
    let err = Client::new("http://127.0.0.1:9")
        .index("@alice/ui")
        .unwrap_err();
    assert!(matches!(err, Error::Transport { .. }), "{err}");
}
