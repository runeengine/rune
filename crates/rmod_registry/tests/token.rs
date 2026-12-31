//! Managing tokens from the command line.

use std::path::Path;
use std::process::{Command, Output};

fn token(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rmod_registry"))
        .current_dir(dir)
        .env("RMOD_REGISTRY_DB", "surrealkv://db")
        .arg("token")
        .args(args)
        .output()
        .unwrap()
}

fn succeed(dir: &Path, args: &[&str]) -> String {
    let output = token(dir, args);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{args:?}: {stderr}");
    String::from_utf8(output.stdout).unwrap()
}

/// The ids and names `token list` shows, without its heading.
fn list(dir: &Path, args: &[&str]) -> Vec<(String, String)> {
    let output = succeed(dir, &[&["list"], args].concat());
    output
        .lines()
        .skip(1)
        .map(|line| {
            let mut fields = line.split_whitespace();
            let id = fields.next().unwrap().to_owned();
            (id, fields.last().unwrap().to_owned())
        })
        .collect()
}

#[test]
fn create_list_revoke() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    assert!(list(dir, &[]).is_empty());

    let secret = succeed(dir, &["create", "--login", "alice", "--name", "laptop"]);
    succeed(dir, &["create", "--login", "alice", "--name", "ci"]);
    // A name cannot send escape sequences to the terminal.
    succeed(dir, &["create", "--login", "bob", "--name", "\u{1b}[2J"]);
    assert!(!succeed(dir, &["list"]).contains(secret.trim()));

    let scopes = ["create", "--login", "bob", "--scopes"];
    assert!(succeed(dir, &scopes).starts_with("account_"));

    let all = list(dir, &[]);
    let names: Vec<&str> = all.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(names, ["laptop", "ci", r"\u{1b}[2J", "cli"]);
    assert_eq!(list(dir, &["--login", "alice"]), all[..2]);

    // Only with the login it belongs to, and once.
    let laptop = &all[0].0;
    assert!(
        !token(dir, &["revoke", "--login", "bob", laptop])
            .status
            .success()
    );
    assert_eq!(list(dir, &[]), all);
    succeed(dir, &["revoke", "--login", "alice", laptop]);
    assert_eq!(list(dir, &[]), all[1..]);
    assert!(
        !token(dir, &["revoke", "--login", "alice", laptop])
            .status
            .success()
    );

    assert!(!token(dir, &["list", "--login", "nobody"]).status.success());
}

#[test]
fn reserved_logins() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let refused = |args: &[&str]| {
        let output = token(dir, args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && stderr.contains("reserved"),
            "{stderr}"
        );
    };
    refused(&["create", "--login", "admin"]);
    let chosen = ["--reserved-names", "acme"];
    succeed(
        dir,
        &[&["create", "--login", "admin"], &chosen[..]].concat(),
    );
    refused(&[&["create", "--login", "acme"], &chosen[..]].concat());
    refused(&["create", "--login", "rmods", "--reserved-names", ""]);
    // The account is there now, so it gets tokens whatever is reserved.
    succeed(dir, &["create", "--login", "admin"]);
}
