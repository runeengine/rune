//! `cargo xtask html-engine`: puts `rune-html` and CEF in one directory, as `rune run` takes them (see
//! `docs/design/html-engine.md`). Only for this machine: there is no archive of it yet.

use crate::{Result, build_mod};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The executable, by which an engine is told from any other directory.
const EXECUTABLE: &str = "rune-html";

/// What only building needs, of the files that CEF comes with.
const NOT_TO_RUN: &[&str] = &["CMakeLists.txt", "archive.json"];

/// What is read of the messages of Cargo.
#[derive(Deserialize)]
struct Message {
    /// Where an executable was built.
    executable: Option<PathBuf>,
    /// Where a build script has libraries from: `native=<directory>`.
    #[serde(default)]
    linked_paths: Vec<String>,
}

/// Builds the engine in the directory `out`. Downloads CEF, if it is not where `CEF_PATH` says.
pub fn build(out: &Path, release: bool) -> Result<()> {
    if !cfg!(target_os = "linux") {
        return Err("the engine is only for Linux so far".into());
    }
    let is_other = |mut entries: fs::ReadDir| entries.next().is_some();
    if !out.join(EXECUTABLE).is_file() && fs::read_dir(out).is_ok_and(is_other) {
        return Err(format!("{} has other files than an engine", out.display()).into());
    }

    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .args(["build", "--locked", "--package", "runeengine_html"])
        .args(["--features", "cef"])
        .arg("--message-format=json-render-diagnostics")
        .current_dir(build_mod::repository())
        .stderr(Stdio::inherit());
    if release {
        cargo.arg("--release");
    }
    let output = cargo
        .output()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !output.status.success() {
        return Err(format!("building {EXECUTABLE} failed ({})", output.status).into());
    }
    let (executable, cef) = find(&String::from_utf8(output.stdout)?)?;

    fs::create_dir_all(out)?;
    copy_files(&cef, out)?;
    copy_files(&cef.join("locales"), &out.join("locales"))?;
    copy(&executable, &out.join(EXECUTABLE))?;
    println!("built {}", out.display());
    Ok(())
}

/// Where the executable and CEF are, by the messages of Cargo.
fn find(messages: &str) -> Result<(PathBuf, PathBuf)> {
    let (mut executable, mut cef) = (None, None);
    for line in messages.lines() {
        let message: Message = serde_json::from_str(line)?;
        executable = message.executable.or(executable);
        let paths = message.linked_paths.iter();
        let mut dirs = paths.filter_map(|path| path.strip_prefix("native=").map(PathBuf::from));
        cef = dirs.find(|dir| dir.join("libcef.so").is_file()).or(cef);
    }
    Ok((
        executable.ok_or("cargo built no executable")?,
        cef.ok_or("cargo did not say where CEF is")?,
    ))
}

/// Copies the files in `from`, without its directories.
fn copy_files(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if entry.file_type()?.is_file() && !NOT_TO_RUN.iter().any(|other| name == *other) {
            copy(&entry.path(), &to.join(&name))?;
        }
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    // Not written over: it may be running.
    let _ = fs::remove_file(to);
    fs::copy(from, to)
        .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_directories_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mine"), "").unwrap();
        build(dir.path(), false).unwrap_err();
    }

    #[test]
    fn cargo_says_where_everything_is() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("libcef.so"), "").unwrap();
        let cef = serde_json::json!({
            "reason": "build-script-executed",
            "linked_paths": ["/other", format!("native={}", dir.path().display())],
        });
        let messages = [
            r#"{"reason":"compiler-artifact","executable":null}"#,
            &cef.to_string(),
            r#"{"reason":"compiler-artifact","executable":"/target/rune-html"}"#,
            r#"{"reason":"build-finished","success":true}"#,
        ];
        let found = find(&messages.join("\n")).unwrap();
        assert_eq!(found, ("/target/rune-html".into(), dir.path().to_owned()));
        find(messages[0]).unwrap_err();
    }
}
