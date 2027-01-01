//! The commands that talk to a registry, against a real server on a local port.

use accounts_server::{AccountsServer, Sites};
use axum::Router;
use jiff::Timestamp;
use registry_core::web::{AccountsServer as AtServer, WebConfig};
use registry_core::{
    AccountStore, AccountsClient, Grant, HttpTransport, Identity, MemoryAccountStore,
    MemoryBlobStore, MemorySiteStore, ReservedNames, TokenKind, UserId, issue_token,
};
use rmod_registry::{MemoryPackageStore, Registry, router, router_with_accounts_server};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

/// The tokens of a person: one for the registry, and one to manage scopes.
struct Tokens {
    registry: String,
    scopes: String,
}

/// Starts a server on its own thread. `serve` is told its address, and gives its routes and what
/// to return from here besides that address.
fn start<T: Send + 'static>(
    serve: impl AsyncFnOnce(&str) -> (Router, T) + Send + 'static,
) -> (String, T) {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let (app, more) = serve(&url).await;
            sender.send((url, more)).unwrap();
            axum::serve(listener, app).await.unwrap();
        });
    });
    receiver.recv().unwrap()
}

async fn sign_up(accounts: &MemoryAccountStore, login: &str) -> UserId {
    let identity = Identity {
        provider: "test".into(),
        subject: login.into(),
    };
    let user = accounts.sign_in(identity, login.into(), Timestamp::now());
    user.await.unwrap().id
}

async fn token(site: &MemorySiteStore, user: &UserId, kind: TokenKind) -> String {
    let now = Timestamp::now();
    let issued = issue_token(site, user, "test".into(), Grant::full(kind), now, None);
    issued.await.unwrap().1.as_str().to_owned()
}

/// Starts a registry with in-memory stores that keeps its own accounts, `alice` and `bob`. Returns
/// its URL and the tokens of each.
fn start_registry() -> (String, [Tokens; 2]) {
    start(async |_| {
        let registry = Registry::new(
            MemoryAccountStore::new(),
            MemorySiteStore::new(),
            MemoryPackageStore::new(),
            MemoryBlobStore::new(),
        );
        let tokens = async |login: &str| {
            let user = sign_up(&registry.accounts, login).await;
            Tokens {
                registry: token(&registry.site, &user, TokenKind::Rmod).await,
                scopes: token(&registry.site, &user, TokenKind::Account).await,
            }
        };
        let tokens = [tokens("alice").await, tokens("bob").await];
        (router(Arc::new(registry)), tokens)
    })
}

/// Starts an accounts server with the account `alice`, and a registry that leaves its accounts to
/// it. Returns the URLs of the registry and of the accounts server, and the tokens of `alice`.
fn start_with_accounts_server() -> (String, String, Tokens) {
    const KEY: &str = "the-key-of-the-mods-which-is-long";
    let (accounts_url, (alice, scopes)) = start(async |url: &str| {
        let server = AccountsServer {
            accounts: MemoryAccountStore::new(),
            site: MemorySiteStore::new(),
            web: WebConfig::new(url, "accounts"),
            reserved_names: ReservedNames::default(),
            sites: Sites::parse("mods=http://localhost", &format!("mods={KEY}")).unwrap(),
        };
        let alice = sign_up(&server.accounts, "alice").await;
        let scopes = token(&server.site, &alice, TokenKind::Account).await;
        (accounts_server::router(Arc::new(server)), (alice, scopes))
    });
    let at = accounts_url.clone();
    let (url, registry) = start(async move |url: &str| {
        let mut registry = Registry::new(
            AccountsClient::new(HttpTransport::new(&at), KEY),
            MemorySiteStore::new(),
            MemoryPackageStore::new(),
            MemoryBlobStore::new(),
        );
        registry.web =
            WebConfig::new(url, "mods").with_accounts_server(AtServer::new(at.clone(), "mods"));
        let token = token(&registry.site, &alice, TokenKind::Rmod).await;
        (router_with_accounts_server(Arc::new(registry)), token)
    });
    (url, accounts_url, Tokens { registry, scopes })
}

/// Someone running `scribe`, with a Rune home of their own.
struct Person<'a> {
    home: &'a Path,
    registry: &'a str,
}

impl Person<'_> {
    /// Runs `scribe` with `args`, typing `input`. Returns whether it succeeded, its output
    /// and its errors.
    fn run(&self, args: &[&str], input: &str) -> (bool, String, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_scribe"))
            .args(args)
            .env("RUNE_HOME", self.home)
            .env("RUNE_REGISTRY", self.registry)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Dropped at once, which ends the input. A command that reads none may have exited.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let output = child.wait_with_output().unwrap();
        (
            output.status.success(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }

    fn succeed(&self, args: &[&str]) -> String {
        let (success, stdout, stderr) = self.run(args, "");
        assert!(success, "{args:?}: {stderr}");
        stdout
    }

    fn fail(&self, args: &[&str]) -> String {
        let (success, stdout, stderr) = self.run(args, "");
        assert!(!success, "{args:?}: {stdout}");
        stderr
    }

    /// Saves both of `tokens`.
    fn login(&self, tokens: &Tokens) {
        for token in [&tokens.registry, &tokens.scopes] {
            let (success, _, stderr) = self.run(&["login"], token);
            assert!(success, "{stderr}");
        }
    }
}

fn write_mod(dir: &Path, name: &str, version: &str) {
    std::fs::create_dir_all(dir).unwrap();
    let manifest = format!(
        "[mod]\nname = \"{name}\"\nversion = \"{version}\"\ndescription = \"The {name} mod\"\n\
         entry = \"mod.wasm\"\n"
    );
    std::fs::write(dir.join("rmod.toml"), manifest).unwrap();
    std::fs::write(dir.join("mod.wasm"), b"\0asm").unwrap();
}

#[test]
fn publish_yank_scopes_and_search() {
    let (url, [alice_tokens, bob_tokens]) = start_registry();
    let tmp = tempfile::tempdir().unwrap();
    let [alice_home, bob_home, dir] = ["alice", "bob", "ui"].map(|name| tmp.path().join(name));
    let ui = dir.to_str().unwrap();
    let alice = Person {
        home: &alice_home,
        registry: &url,
    };
    let bob = Person {
        home: &bob_home,
        registry: &url,
    };
    write_mod(&dir, "@acme/ui", "1.0.0");

    // A schema the registry would refuse is found before anything is sent.
    let manifest = std::fs::read_to_string(dir.join("rmod.toml")).unwrap();
    let with_config = format!("{manifest}\n[config]\nschema = \"config.schema.json\"\n");
    std::fs::write(dir.join("rmod.toml"), with_config).unwrap();
    std::fs::write(dir.join("config.schema.json"), "{}").unwrap();
    let stderr = alice.fail(&["publish", ui]);
    assert!(stderr.contains("invalid config schema"), "{stderr}");

    // And so is a name that Rune does not know, or a key.
    let requires = |name: &str| format!("{manifest}\n[runtime.rune]\nrequires = [\"{name}\"]\n");
    std::fs::write(dir.join("rmod.toml"), requires("render2b")).unwrap();
    let stderr = alice.fail(&["publish", ui]);
    let expected = "rmod.toml: `requires` in [runtime.rune] has \"render2b\", which is not known";
    assert!(stderr.contains(expected), "{stderr}");
    std::fs::write(
        dir.join("rmod.toml"),
        requires("render2d").replace("requires", "require"),
    )
    .unwrap();
    let stderr = alice.fail(&["publish", ui]);
    let expected = "rmod.toml: [runtime.rune] has the key \"require\", which is not known";
    assert!(stderr.contains(expected), "{stderr}");
    std::fs::write(dir.join("rmod.toml"), &manifest).unwrap();

    // Changes need a token, and say how to save one; reading does not.
    for args in [
        &["publish", ui][..],
        &["yank", "@acme/ui", "1.0.0"],
        &["scope", "create", "@acme"],
        &["scope", "add", "@acme", "bob"],
    ] {
        let stderr = alice.fail(args);
        let hint = format!("scribe login --registry {url}");
        assert!(stderr.contains(&hint), "{stderr}");
    }
    assert_eq!(alice.succeed(&["search"]), "");
    let stderr = alice.fail(&["scope", "list", "@acme"]);
    assert!(stderr.contains("has no scope named `@acme`"), "{stderr}");
    assert!(!stderr.contains("scribe login"), "{stderr}");

    alice.login(&alice_tokens);
    bob.login(&bob_tokens);

    // Mods are published in a scope, which has to be made first.
    write_mod(&dir, "ui", "1.0.0");
    let stderr = alice.fail(&["publish", ui]);
    assert!(stderr.contains("`@alice/ui`"), "{stderr}");
    write_mod(&dir, "@acme/ui", "1.0.0");
    let stderr = alice.fail(&["publish", ui]);
    assert!(stderr.contains("`scribe scope create @acme`"), "{stderr}");
    alice.succeed(&["scope", "create", "@acme"]);
    let stderr = bob.fail(&["scope", "create", "acme"]);
    assert!(stderr.contains("exists already"), "{stderr}");
    assert_eq!(
        alice.succeed(&["publish", ui]),
        format!("Published @acme/ui 1.0.0 to {url}\n")
    );
    let stderr = alice.fail(&["publish", ui]);
    assert!(stderr.contains("already published"), "{stderr}");

    // Members.
    write_mod(&dir, "@acme/ui", "1.1.0");
    let stderr = bob.fail(&["publish", ui]);
    assert!(stderr.contains("not a member"), "{stderr}");
    assert!(!stderr.contains("scribe login"), "{stderr}");
    alice.succeed(&["scope", "add", "@acme", "bob"]);
    // The `@` can be left out, since it means something in some shells.
    assert_eq!(
        bob.succeed(&["scope", "list", "acme"]),
        "alice (admin)\nbob\n"
    );
    bob.succeed(&["publish", ui]);
    let stderr = bob.fail(&["scope", "remove", "@acme", "alice"]);
    assert!(stderr.contains("not an admin"), "{stderr}");
    alice.succeed(&["scope", "add", "@acme", "bob", "--admin"]);
    bob.succeed(&["scope", "remove", "@acme", "alice"]);
    assert_eq!(bob.succeed(&["scope", "list", "@acme"]), "bob (admin)\n");
    let stderr = bob.fail(&["scope", "remove", "@acme", "bob"]);
    assert!(stderr.contains("must keep an admin"), "{stderr}");

    // Yanked versions are not the newest found.
    assert_eq!(
        bob.succeed(&["search", "U"]),
        "@acme/ui 1.1.0 - The @acme/ui mod\n"
    );
    bob.succeed(&["yank", "@acme/ui", "1.1.0"]);
    assert_eq!(
        bob.succeed(&["search"]),
        "@acme/ui 1.0.0 - The @acme/ui mod\n"
    );
    bob.succeed(&["yank", "@acme/ui", "1.1.0", "--undo"]);
    assert_eq!(
        bob.succeed(&["search"]),
        "@acme/ui 1.1.0 - The @acme/ui mod\n"
    );

    let (success, stdout, stderr) = bob.run(&["search", "nothing"], "");
    assert!(success);
    assert_eq!((stdout.as_str(), stderr.as_str()), ("", "No mods found\n"));
    let (_, stdout, stderr) = bob.run(&["search", "--page", "2"], "");
    assert_eq!(stdout, "");
    assert!(stderr.contains("of 1 mods"), "{stderr}");

    // What looks left out is only a warning.
    let publish_sprite = |version: &str, more: &str| {
        write_mod(&dir, "@acme/sprite", version);
        let manifest = std::fs::read_to_string(dir.join("rmod.toml")).unwrap();
        std::fs::write(dir.join("rmod.toml"), format!("{manifest}\n{more}\n")).unwrap();
        std::fs::write(dir.join("mod.wasm"), "\0asm bevy_sprite::sprite::Sprite").unwrap();
        let (success, stdout, stderr) = bob.run(&["publish", ui], "");
        assert!(success, "{stderr}");
        assert!(stdout.starts_with("Published @acme/sprite"), "{stdout}");
        stderr
    };
    assert_eq!(
        publish_sprite("1.0.0", ""),
        "warning: mod.wasm names `bevy_sprite::...`, but `requires` in [runtime.rune] of rmod.toml \
         does not have `render2d`\n"
    );
    let declared = "[runtime.rune]\nrequires = [\"render2d\"]";
    assert_eq!(publish_sprite("1.1.0", declared), "");
    assert_eq!(publish_sprite("1.2.0", "[compat]\nother = \"1\""), "");
}

#[test]
fn scopes_are_managed_at_the_accounts_server() {
    let (url, accounts, tokens) = start_with_accounts_server();
    let tmp = tempfile::tempdir().unwrap();
    let [home, dir] = ["home", "ui"].map(|name| tmp.path().join(name));
    let ui = dir.to_str().unwrap();
    let alice = Person {
        home: &home,
        registry: &url,
    };
    write_mod(&dir, "@acme/ui", "1.0.0");

    // Only the registry is configured, which says where its scopes are managed.
    let (success, stdout, stderr) = alice.run(&["login"], &tokens.registry);
    assert!(success, "{stderr}");
    assert!(stderr.contains(&format!("{accounts}/account")), "{stderr}");
    assert!(
        stdout.contains(&format!("Logged in to {url} as alice;")),
        "{stdout}"
    );
    let stderr = alice.fail(&["scope", "create", "@acme"]);
    for expected in [
        format!("created at {accounts}/account"),
        format!("scribe login --registry {url} --paste"),
    ] {
        assert!(stderr.contains(&expected), "{stderr}");
    }
    let (success, stdout, stderr) = alice.run(&["login"], &tokens.scopes);
    assert!(success, "{stderr}");
    let expected = format!("Logged in to {accounts} as alice to manage scopes;");
    assert!(stdout.contains(&expected), "{stdout}");

    alice.succeed(&["scope", "create", "@acme"]);
    alice.succeed(&["publish", ui]);
    let listed = alice.succeed(&["scope", "list", "@acme"]);
    assert_eq!(listed, "alice (admin)\n");

    // Both tokens are forgotten, and then there are none.
    let stdout = alice.succeed(&["logout"]);
    assert!(
        stdout.contains(&url) && stdout.contains(&accounts),
        "{stdout}"
    );
    alice.fail(&["publish", ui]);
    alice.fail(&["scope", "create", "@other"]);
    let stdout = alice.succeed(&["logout"]);
    assert!(stdout.contains("No token saved"), "{stdout}");
}

/// Writes a mod that takes a config with `properties`, and with `more` in its `rmod.toml`.
fn write_configured(dir: &Path, name: &str, properties: &str, more: &str) {
    write_mod(dir, name, "1.0.0");
    let manifest = std::fs::read_to_string(dir.join("rmod.toml")).unwrap();
    let manifest = format!("{manifest}\n[config]\nschema = \"config.schema.json\"\n{more}");
    std::fs::write(dir.join("rmod.toml"), manifest).unwrap();
    let schema = format!(
        "{{ \"$schema\": \"https://json-schema.org/draft/2020-12/schema\", \"type\": \"object\", \
         \"additionalProperties\": false, \"properties\": {properties} }}"
    );
    std::fs::write(dir.join("config.schema.json"), schema).unwrap();
}

#[test]
fn what_a_mod_passes_on_is_checked() {
    let (url, [tokens, _]) = start_registry();
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let alice = Person {
        home: &home,
        registry: &url,
    };
    alice.login(&tokens);
    alice.succeed(&["scope", "create", "alice"]);
    let paths = tmp.path().join("paths");
    let max = r#"{ "max": { "type": "integer", "maximum": 500 }, "on": { "type": "boolean" },
        "url": { "x-rmod-project-only": true } }"#;
    write_configured(&paths, "@alice/paths", max, "");
    alice.succeed(&["publish", paths.to_str().unwrap()]);

    let dir = tmp.path().join("enemies");
    let enemies = dir.to_str().unwrap();
    let write = |limit: &str, passed: &str| {
        let properties = format!("{{ \"limit\": {limit} }}");
        let more = format!(
            "[dependencies.paths]\npackage = \"@alice/paths\"\nversion = \"1\"\n{passed}\n"
        );
        write_configured(&dir, "@alice/enemies", &properties, &more);
    };
    for (limit, passed, expected) in [
        (
            r#"{ "type": "string" }"#,
            "bind.max = \"limit\"",
            "it takes integer, not string",
        ),
        ("true", "bind.max = \"limits\"", "it has no `limits`"),
        ("true", "bind.min = \"limit\"", "does not take `min`"),
        ("true", "config.max = 501", "501 is greater than"),
        (
            "true",
            "config.url = 1",
            "only the project can decide `url`",
        ),
    ] {
        write(limit, passed);
        let stderr = alice.fail(&["publish", enemies]);
        assert!(stderr.contains(expected), "{expected}: {stderr}");
    }
    write(r#"{ "type": "integer" }"#, "bind.max = \"limit\"");
    let (success, _, stderr) = alice.run(&["publish", enemies], "");
    assert!(success, "{stderr}");
    let expected = "warning: @alice/paths 1.0.0: `limit` can be more than 500, but is passed to \
                    `@alice/paths` as `max`\n";
    assert_eq!(stderr, expected);

    // Two that write the same item are found when they are installed.
    let others = tmp.path().join("others");
    write_configured(
        &others,
        "others",
        "{}",
        "[dependencies.paths]\npackage = \"@alice/paths\"\nversion = \"1\"\nconfig.max = 1\n",
    );
    let project = tmp.path().join("game");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(
        project.join("rune.toml"),
        "[project]\nname = \"game\"\nversion = \"0.1.0\"\n[mods]\n\
         enemies = \"@alice/enemies@1\"\nothers = { path = \"../others\" }\n",
    )
    .unwrap();
    let stderr = alice.fail(&["install", "--project", project.to_str().unwrap()]);
    let expected = "`@alice/enemies` and `others` cannot be used together: both write `max` of \
                    `@alice/paths`";
    assert!(stderr.contains(expected), "{stderr}");

    // So is one that writes what only the project decides, which was never published.
    let passed =
        "[dependencies.paths]\npackage = \"@alice/paths\"\nversion = \"1\"\nconfig.url = 1\n";
    write_configured(&others, "others", "{}", passed);
    let stderr = alice.fail(&["install", "--project", project.to_str().unwrap()]);
    let expected = "only the project can decide `url` of `@alice/paths`, but `others` writes it";
    assert!(stderr.contains(expected), "{stderr}");
}
