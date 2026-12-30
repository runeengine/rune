//! `scribe build`: building a mod written in Rust.

use crate::Error;
use rmod::Manifest;
use serde::Deserialize;
use std::fs;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The target mods are built for.
const TARGET: &str = "wasm32-wasip2";

/// What is read of the messages of `cargo build --message-format json`.
#[derive(Deserialize)]
struct Message {
    reason: String,
    #[serde(default)]
    manifest_path: PathBuf,
    #[serde(default)]
    filenames: Vec<PathBuf>,
}

/// Builds the crate in the mod directory `dir` with Cargo, for release, and copies the wasm
/// component it makes to the entry `rmod.toml` names. Returns where that is.
/// With `offline`, Cargo downloads nothing.
///
/// Cargo decides what has to be compiled again. An entry that is already what it made is not
/// written.
///
/// What Cargo has to say goes to standard error.
pub fn build_mod(dir: &Path, offline: bool) -> Result<PathBuf, Error> {
    let manifest = Manifest::from_mod_dir(dir).map_err(Error::ModManifest)?;
    let crate_manifest = dir.join("Cargo.toml");
    if !crate_manifest.is_file() {
        return Err(failed(
            dir,
            "it has no Cargo.toml, and only mods written in Rust can be built".to_owned(),
        ));
    }

    let component = run_cargo(dir, &crate_manifest, offline)?;
    let entry = dir.join(&manifest.module.entry);
    let io_error = |path: &Path, source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    if let Some(parent) = entry.parent() {
        fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
    }
    let built = fs::read(&component).map_err(|e| io_error(&component, e))?;
    if fs::read(&entry).ok().as_ref() != Some(&built) {
        fs::write(&entry, built).map_err(|e| io_error(&entry, e))?;
    }
    Ok(entry)
}

fn failed(dir: &Path, reason: String) -> Error {
    Error::Build {
        dir: dir.to_path_buf(),
        reason,
    }
}

/// Builds the crate in `dir`, whose manifest is `crate_manifest`, and returns the component Cargo
/// says it made: where it is and how it is named depend on the crate and the user's settings.
fn run_cargo(dir: &Path, crate_manifest: &Path, offline: bool) -> Result<PathBuf, Error> {
    // In the directory, for the `rust-toolchain.toml` and `.cargo/config.toml` that apply there.
    let mut cargo = Command::new("cargo")
        .args(["build", "--lib", "--release", "--target", TARGET])
        .arg("--message-format=json-render-diagnostics")
        .args(offline.then_some("--offline"))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| cannot_run_cargo(dir, e))?;

    let is_crate = |path: &Path| match (path.canonicalize(), crate_manifest.canonicalize()) {
        (Ok(path), Ok(crate_manifest)) => path == crate_manifest,
        _ => false,
    };
    let mut component = None;
    let stdout = cargo.stdout.take().expect("stdout is piped");
    for line in BufReader::new(stdout).lines() {
        let line = line.map_err(|e| failed(dir, format!("cannot read what cargo says: {e}")))?;
        // Other lines are not from Cargo itself.
        let Ok(message) = serde_json::from_str::<Message>(&line) else {
            continue;
        };
        // Dependencies, and other members of a workspace, can make components too.
        if message.reason == "compiler-artifact" && is_crate(&message.manifest_path) {
            let is_wasm = |file: &PathBuf| file.extension().is_some_and(|e| e == "wasm");
            component = message.filenames.into_iter().find(is_wasm).or(component);
        }
    }
    let status = cargo
        .wait()
        .map_err(|e| failed(dir, format!("cannot wait for cargo: {e}")))?;
    if !status.success() {
        let hint = if lacks_target(dir) {
            format!("; Rust cannot build for {TARGET} yet: run `rustup target add {TARGET}`")
        } else {
            String::new()
        };
        return Err(failed(dir, format!("cargo failed ({status}){hint}")));
    }
    component.ok_or_else(|| {
        let reason = "the crate makes no wasm component: Cargo.toml needs \
                      `crate-type = [\"cdylib\"]` under [lib]";
        failed(dir, reason.to_owned())
    })
}

fn cannot_run_cargo(dir: &Path, error: io::Error) -> Error {
    if error.kind() == io::ErrorKind::NotFound {
        return Error::NoCargo {
            dir: dir.to_path_buf(),
        };
    }
    failed(dir, format!("cannot run cargo: {error}"))
}

/// Whether the Rust used in `dir` has no standard library for [`TARGET`], if it can tell.
fn lacks_target(dir: &Path) -> bool {
    let output = Command::new("rustc")
        .args(["--print", "target-libdir", "--target", TARGET])
        .current_dir(dir)
        .output();
    match output {
        Ok(output) if output.status.success() => {
            let libdir = String::from_utf8_lossy(&output.stdout);
            !Path::new(libdir.trim()).is_dir()
        }
        _ => false,
    }
}
