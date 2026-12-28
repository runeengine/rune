//! `rune run` with an rpak, with a toolchain whose runtimes are scripts.
#![cfg(unix)]

use rpak::Package;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PROJECT: &str = r#"
[project]
name = "game"
version = "0.1.0"
rune = "0.0.3"

[mods]
physics = "1.2"
ui = { path = "../only/where/it/was/made" }
"#;

/// Says how it was started, and the mods it was given.
const RUNTIME: &str =
    "#!/bin/sh\necho \"$0 $*\"\nwhile [ \"$1\" != --mods ]; do shift; done\ncat \"$2\"\n";

struct Setup {
    dir: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        let setup = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let toolchain = setup.path("home/toolchains/0.0.3");
        fs::create_dir_all(toolchain.join("web")).unwrap();
        fs::write(
            toolchain.join("toolchain.toml"),
            "version = \"0.0.3\"\ncontracts = [1]\nexecutable = \"rune-rt\"\n",
        )
        .unwrap();
        for executable in ["rune-rt", "web/rune-rt-web"] {
            let path = toolchain.join(executable);
            fs::write(&path, RUNTIME).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        setup
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    /// Writes an rpak whose mods are for Rune `compat`.
    fn write_rpak(&self, compat: &str) -> PathBuf {
        let module = |name: &str, version: &str| {
            let toml = format!(
                "[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"{name}.wasm\"\n\
                 [compat]\nrune = \"{compat}\"\n"
            );
            rmod::Package::new(toml, b"component".to_vec()).unwrap()
        };
        let mods = [module("physics", "1.2.3"), module("ui", "0.1.0")];
        let assets = BTreeMap::from([("img/a.png".to_owned(), b"png".to_vec())]);
        let package = Package::new(PROJECT.to_owned(), None, mods, assets).unwrap();
        let path = self.path("game.rpak");
        fs::write(&path, package.to_archive()).unwrap();
        path
    }

    fn run(&self, path: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rune"))
            .args(["run", "--offline"])
            .arg(path)
            .args(args)
            .env("RUNE_HOME", self.path("home"))
            .output()
            .unwrap()
    }

    /// The rpaks that are unpacked, and what is left of any other.
    fn unpacked(&self) -> Vec<PathBuf> {
        fs::read_dir(self.path("home/cache/rpaks"))
            .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
            .unwrap_or_default()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn runs_unpacked_with_the_mods_it_bundles() {
    let setup = Setup::new();
    let rpak = setup.write_rpak("0.0.3");
    // Neither the mod store nor a registry has the mods.
    let output = setup.run(&rpak, &["--", "--level", "2"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let [dir] = setup.unpacked().try_into().unwrap();
    assert_eq!(fs::read(dir.join("assets/img/a.png")).unwrap(), b"png");

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let started = format!("-- {} --level 2", dir.display());
    assert!(stdout.contains(&started), "{stdout}");
    for name in ["physics", "ui"] {
        let dir = dir.join("mods").join(name);
        assert!(stdout.contains(dir.to_str().unwrap()), "{stdout}");
    }

    // Not unpacked again.
    fs::write(dir.join("kept"), "").unwrap();
    let output = setup.run(&rpak, &["--web"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(stdout.contains("web/rune-rt-web --contract 1"), "{stdout}");
    assert_eq!(setup.unpacked(), std::slice::from_ref(&dir));
    assert!(dir.join("kept").is_file());
}

#[test]
fn an_rpak_that_cannot_run_is_refused() {
    let setup = Setup::new();
    let bad = setup.path("bad.rpak");
    fs::write(&bad, "not an rpak").unwrap();
    let output = setup.run(&bad, &[]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("bad.rpak: invalid rpak archive"),
        "{message}"
    );
    assert!(setup.unpacked().is_empty());

    let output = setup.run(&setup.write_rpak("0.0.2"), &[]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("physics"), "{message}");

    let other = setup.path("game.zip");
    fs::write(&other, "").unwrap();
    let message = stderr(&setup.run(&other, &[]));
    assert!(message.contains("not a directory or an rpak"), "{message}");
}
