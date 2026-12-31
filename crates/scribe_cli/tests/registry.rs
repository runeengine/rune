//! The commands that talk to a registry, against a real server on a local port.

use registry_core::{
    AccountStore, Grant, Identity, MemoryAccountStore, MemoryBlobStore, MemorySiteStore,
    RegistryKind, issue_token,
};
use rmod_registry::{MemoryPackageStore, Registry, router};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

/// Starts a registry with in-memory stores and the accounts `alice` and `bob` on its own
/// thread. Returns its URL and a token with every permission for each.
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
            let accounts = &registry.accounts;
            let now = jiff::Timestamp::now();
            let token = async |login: &str| {
                let identity = Identity {
                    provider: "test".into(),
                    subject: login.into(),
                };
                let user = accounts.sign_in(identity, login.into(), now).await.unwrap();
                let grant = Grant::full(RegistryKind::Rmod);
                let issued = issue_token(&registry.site, &user.id, "test".into(), grant, now, None);
                issued.await.unwrap().1.as_str().to_owned()
            };
            let tokens = [token("alice").await, token("bob").await];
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

    fn login(&self, token: &str) {
        let (success, _, stderr) = self.run(&["login"], token);
        assert!(success, "{stderr}");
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
    let (url, [alice_token, bob_token]) = start_registry();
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
    std::fs::write(dir.join("rmod.toml"), manifest).unwrap();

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

    alice.login(&alice_token);
    bob.login(&bob_token);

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
    let (url, [token, _]) = start_registry();
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let alice = Person {
        home: &home,
        registry: &url,
    };
    alice.login(&token);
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
