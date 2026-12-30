//! `rune run --web`, with a toolchain whose web runtime is a script.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

/// A Rune home with toolchain 0.0.3 installed in it, and a project without mods.
fn setup() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let toolchain = dir.path().join("home/toolchains/0.0.3");
    fs::create_dir_all(&toolchain).unwrap();
    fs::write(
        toolchain.join("toolchain.toml"),
        "version = \"0.0.3\"\ncontracts = [1]\nexecutable = \"rune-rt\"\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("project")).unwrap();
    fs::write(
        dir.path().join("project/rune.toml"),
        "[project]\nname = \"game\"\nversion = \"0.1.0\"\n\n[compat]\nrune = \"0.0.3\"\n",
    )
    .unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["run", "--web", "--offline"])
        .arg(dir.join("project"))
        .args(args)
        .env("RUNE_HOME", dir.join("home"))
        .output()
        .unwrap()
}

#[test]
fn starts_the_web_server_by_the_contract() {
    let dir = setup();
    let web = dir.path().join("home/toolchains/0.0.3/web");
    fs::create_dir(&web).unwrap();
    let script = web.join("rune-web-server");
    fs::write(&script, "#!/bin/sh\necho \"started: $*\"\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

    let output = run(dir.path(), &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{output:?}");
    let project = dir.path().join("project");
    let started = format!("started: --contract 1 -- {}", project.display());
    assert!(stdout.contains(&started), "{stdout}");
}

#[test]
fn a_toolchain_without_a_web_runtime_is_refused() {
    let dir = setup();
    let output = run(dir.path(), &[]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("toolchain 0.0.3 cannot run projects in a browser"),
        "{stderr}"
    );
}

#[test]
fn options_a_browser_cannot_honor_are_refused() {
    let dir = setup();
    for args in [&["--minimal"][..], &["--", "--level", "2"]] {
        let output = run(dir.path(), args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{stderr}");
        assert!(stderr.contains("cannot be used with"), "{stderr}");
    }
}
