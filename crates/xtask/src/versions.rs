//! `cargo xtask check-versions`: the crates of a release have the same version, by the rules of
//! `docs/design/toolchains.md` ("Keeping releases in lockstep"). Run by CI.
//!
//! Each crate names its release in its own manifest, which Cargo leaves to other tools:
//!
//! ```toml
//! [package.metadata.rune]
//! release = "front"
//! ```

use crate::Result;
use crate::commit_msg::Report;
use semver::Version;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;

/// The releases whose crates share a version.
const RELEASES: [&str; 4] = ["runtime", "front", "rpak_launcher", "registries"];

/// What crates with a version of their own name instead.
const OWN: &str = "own";

/// Belongs to no release: it only serves this repository.
const SKIPPED: &str = "xtask";

/// What `cargo metadata` says, as far as it is read here.
#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: Version,
    /// `[package.metadata]`, null without one.
    metadata: Value,
}

/// Checks the crates of the workspace of the current directory.
pub fn check_versions() -> Result<Report> {
    // Set when run by Cargo: the same one then reads the manifests.
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .map_err(|e| format!("cannot run `cargo metadata`: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "`cargo metadata` failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout)?;
    Ok(check(&metadata.packages))
}

fn check(packages: &[Package]) -> Report {
    let mut report = Report::default();
    let known = format!("{}, or {OWN} for a shared crate", RELEASES.join(", "));
    let mut releases: BTreeMap<&str, Vec<&Package>> = BTreeMap::new();
    for package in packages.iter().filter(|package| package.name != SKIPPED) {
        let name = &package.name;
        match package.metadata.pointer("/rune/release") {
            None => report.errors.push(format!(
                "{name} names no release: add `release = \"...\"` under \
                 [package.metadata.rune] to its Cargo.toml, one of {known}"
            )),
            Some(Value::String(release)) if release == OWN => {}
            Some(Value::String(release)) if RELEASES.contains(&release.as_str()) => {
                releases.entry(release).or_default().push(package);
            }
            Some(release) => report.errors.push(format!(
                "{name} names an unknown release, {release}: use one of {known}"
            )),
        }
    }
    for (release, packages) in releases {
        let versions: BTreeSet<_> = packages.iter().map(|package| &package.version).collect();
        if versions.len() > 1 {
            let crates: Vec<_> = packages
                .iter()
                .map(|package| format!("{} {}", package.name, package.version))
                .collect();
            report.errors.push(format!(
                "the crates of the {release} release have different versions: {}. Raise them \
                 together",
                crates.join(", ")
            ));
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn package(name: &str, version: &str, metadata: Value) -> Package {
        serde_json::from_value(json!({
            "name": name,
            "version": version,
            "metadata": metadata,
        }))
        .unwrap()
    }

    fn of(release: &str, name: &str, version: &str) -> Package {
        package(name, version, json!({ "rune": { "release": release } }))
    }

    #[test]
    fn releases_move_apart() {
        let report = check(&[
            of("runtime", "a", "0.0.2"),
            of("runtime", "b", "0.0.2"),
            of("front", "c", "0.0.1"),
            of("own", "d", "0.3.0"),
            of("own", "e", "0.4.0"),
        ]);
        assert_eq!(report, Report::default());
    }

    #[test]
    fn crates_of_a_release_share_a_version() {
        // Any difference counts, that of a pre-release too.
        for version in ["0.0.1", "0.0.2-rc.1"] {
            let report = check(&[
                of("runtime", "a", "0.0.2"),
                of("front", "b", "0.0.1"),
                of("runtime", "c", version),
            ]);
            assert_eq!(report.errors.len(), 1, "{report:?}");
            let expected =
                format!("runtime release have different versions: a 0.0.2, c {version}.");
            assert!(report.errors[0].contains(&expected), "{report:?}");
        }
    }

    #[test]
    fn every_crate_names_a_release() {
        for metadata in [
            Value::Null,
            json!({ "docs": { "rs": {} } }),
            json!({ "rune": {} }),
        ] {
            let report = check(&[package("a", "0.0.1", metadata)]);
            assert_eq!(report.errors.len(), 1, "{report:?}");
            assert!(report.errors[0].starts_with("a names no release"));
        }
        assert_eq!(
            check(&[package("xtask", "0.0.1", Value::Null)]),
            Report::default()
        );
    }

    #[test]
    fn unknown_releases_are_refused() {
        for release in [json!("Front"), json!(""), json!(1), json!(["front"])] {
            let report = check(&[package(
                "a",
                "0.0.1",
                json!({ "rune": { "release": release } }),
            )]);
            assert_eq!(report.errors.len(), 1, "{report:?}");
            assert!(report.errors[0].starts_with("a names an unknown release"));
        }
    }
}
