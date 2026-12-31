//! `scribe build`: building a mod written in Rust.

use crate::Error;
use rmod::{ConfigSchema, MANIFEST_FILE_NAME, Manifest};
use semver::Version;
use serde::Deserialize;
use std::fs;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The target mods are built for.
const TARGET: &str = "wasm32-wasip2";

/// The example of a crate that prints the schema of the mod's config, so that it can be made of the types
/// that read the config.
const SCHEMA_EXAMPLE: &str = "config_schema";

/// What is read of the messages of `cargo build --message-format json`.
#[derive(Deserialize)]
struct Message {
    reason: String,
    #[serde(default)]
    manifest_path: PathBuf,
    #[serde(default)]
    filenames: Vec<PathBuf>,
}

/// What is read of the output of `cargo metadata`.
#[derive(Deserialize)]
struct Metadata {
    packages: Vec<CargoPackage>,
}

#[derive(Deserialize)]
struct CargoPackage {
    version: Version,
    manifest_path: PathBuf,
}

/// Builds the crate in the mod directory `dir` with Cargo, for release, and copies the wasm
/// component it makes to the entry `rmod.toml` names. Returns where that is.
///
/// If the crate has an example called `config_schema`, in `examples/config_schema.rs`, runs that on this
/// machine and writes what it prints to the config schema that `rmod.toml` names.
///
/// Fails before building if the crate has another version than the mod. A crate without a version
/// can be of any mod. With `offline`, Cargo downloads nothing.
///
/// Cargo decides what has to be compiled again. An entry that is already what it made is not
/// written.
///
/// What Cargo has to say goes to standard error.
pub fn build_mod(dir: &Path, offline: bool) -> Result<PathBuf, Error> {
    let manifest = Manifest::from_mod_dir(dir).map_err(Error::ModManifest)?;
    let failed = |reason| failed(dir, reason);
    let crate_manifest = dir.join("Cargo.toml");
    if !crate_manifest.is_file() {
        return Err(failed(
            "it has no Cargo.toml, and only mods written in Rust can be built".to_owned(),
        ));
    }

    let version = &manifest.module.version;
    if let Some(crate_version) = crate_version(dir, &crate_manifest)?
        && crate_version != *version
    {
        return Err(failed(format!(
            "its version is {version} in {MANIFEST_FILE_NAME}, but {crate_version} in Cargo.toml: \
             make them the same"
        )));
    }

    if dir.join(format!("examples/{SCHEMA_EXAMPLE}.rs")).is_file() {
        write_schema(dir, &manifest, offline)?;
    }
    let component = run_cargo(dir, &crate_manifest, offline)?;
    let entry = dir.join(&manifest.module.entry);
    let built = fs::read(&component).map_err(|e| io_error(&component, e))?;
    write_changed(&entry, &built)?;
    Ok(entry)
}

/// Writes `contents` to `path`, and makes the directories it is in, unless it is there already.
fn write_changed(path: &Path, contents: &[u8]) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
    }
    if fs::read(path).ok().as_deref() != Some(contents) {
        fs::write(path, contents).map_err(|e| io_error(path, e))?;
    }
    Ok(())
}

fn io_error(path: &Path, source: io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Runs [`SCHEMA_EXAMPLE`] of the crate in `dir`, and writes the schema it prints to where `manifest` says.
/// One that could not be published is refused.
fn write_schema(dir: &Path, manifest: &Manifest, offline: bool) -> Result<(), Error> {
    let example = format!("examples/{SCHEMA_EXAMPLE}.rs");
    let Some(config) = &manifest.config else {
        let reason = format!(
            "{example} is for a config schema, but {MANIFEST_FILE_NAME} names none: add \
             `schema = \"config.schema.json\"` under [config]"
        );
        return Err(failed(dir, reason));
    };
    let mut cargo = Command::new("cargo");
    cargo.args(["run", "--quiet", "--example", SCHEMA_EXAMPLE]);
    // Also if the crate says that it is built for wasm.
    if let Some(host) = host(dir) {
        cargo.args(["--target", &host]);
    }
    let output = cargo
        .args(offline.then_some("--offline"))
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| cannot_run_cargo(dir, e))?;
    if !output.status.success() {
        let reason = format!("{example} failed ({})", output.status);
        return Err(failed(dir, reason));
    }
    let invalid = |e: String| failed(dir, format!("{example} prints no config schema: {e}"));
    let schema = String::from_utf8(output.stdout).map_err(|e| invalid(e.to_string()))?;
    ConfigSchema::parse(&schema, rune_manifest::CONFIG_KEYWORDS, |_, _| Ok(()))
        .and_then(|schema| schema.check_bound(manifest))
        .map_err(invalid)?;
    write_changed(&dir.join(&config.schema), schema.as_bytes())
}

/// The target of this machine, if the Rust used in `dir` can tell.
fn host(dir: &Path) -> Option<String> {
    let output = Command::new("rustc")
        .args(["--print", "host-tuple"])
        .current_dir(dir)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let host = String::from_utf8(output.stdout).ok()?;
    (output.status.success() && !host.trim().is_empty()).then(|| host.trim().to_owned())
}

fn failed(dir: &Path, reason: String) -> Error {
    Error::Build {
        dir: dir.to_path_buf(),
        reason,
    }
}

/// The version of the crate in `dir`, whose manifest is `crate_manifest`, if it has one. Cargo is
/// asked for it, since a crate can take it from its workspace.
fn crate_version(dir: &Path, crate_manifest: &Path) -> Result<Option<Version>, Error> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| cannot_run_cargo(dir, e))?;
    if !output.status.success() {
        return Err(failed(dir, format!("cargo failed ({})", output.status)));
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout)
        .map_err(|e| failed(dir, format!("cannot read what cargo says: {e}")))?;
    Ok(metadata
        .packages
        .into_iter()
        .find(|package| is_same_file(&package.manifest_path, crate_manifest))
        .map(|package| package.version)
        // What Cargo says of crates without a version.
        .filter(|version| *version != Version::new(0, 0, 0)))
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

    let mut component = None;
    let stdout = cargo.stdout.take().expect("stdout is piped");
    for line in BufReader::new(stdout).lines() {
        let line = line.map_err(|e| failed(dir, format!("cannot read what cargo says: {e}")))?;
        // Other lines are not from Cargo itself.
        let Ok(message) = serde_json::from_str::<Message>(&line) else {
            continue;
        };
        // Dependencies, and other members of a workspace, can make components too.
        if message.reason == "compiler-artifact"
            && is_same_file(&message.manifest_path, crate_manifest)
        {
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

/// Whether `a` and `b` are paths of the same file, which is there.
fn is_same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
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
