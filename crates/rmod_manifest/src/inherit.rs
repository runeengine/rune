//! Taking the version of a mod from the manifest of another package manager.

use crate::Error;
use semver::Version;
use serde::Deserialize;
use std::path::{Component, Path, PathBuf};
use toml_edit::{DocumentMut, Item, TableLike};

const CARGO: &str = "Cargo.toml";
const NPM: &str = "package.json";

/// `manifest_toml`, the contents of the `rmod.toml` in `dir`, with the version itself where it
/// says which file to take it from, such as `version = { from = "Cargo.toml" }`.
///
/// What is given to others has to be this, since they do not have that file. A manifest that
/// writes its version, or that is not valid, is returned as it is.
pub fn inherit_version(manifest_toml: String, dir: &Path) -> Result<String, Error> {
    // Whoever parses the manifest says what is wrong with it.
    let Ok(mut manifest) = manifest_toml.parse::<DocumentMut>() else {
        return Ok(manifest_toml);
    };
    let version = manifest
        .get_mut("mod")
        .and_then(Item::as_table_like_mut)
        .and_then(|module| module.get_mut("version"));
    let Some((item, from)) = version.and_then(|item| {
        let from = source(item.as_table_like()?);
        Some((item, from))
    }) else {
        return Ok(manifest_toml);
    };

    let version = read_version(dir, &from?)?;
    let mut value = toml_edit::Value::from(version.to_string());
    if let Some(old) = item.as_value() {
        // The spaces and the comment around it.
        *value.decor_mut() = old.decor().clone();
    }
    *item = Item::Value(value);
    Ok(manifest.to_string())
}

/// The file that `version`, a table, names.
fn source(version: &dyn TableLike) -> Result<PathBuf, Error> {
    let from = version.get("from").and_then(Item::as_str);
    let Some(from) = from.filter(|_| version.len() == 1) else {
        return Err(Error::Invalid(format!(
            "version must be a version, or `{{ from = \"{CARGO}\" }}`"
        )));
    };
    let path = PathBuf::from(from);
    // The same on every machine.
    let relative = path.components().all(|component| {
        matches!(
            component,
            Component::Normal(_) | Component::ParentDir | Component::CurDir
        )
    });
    if !relative {
        return Err(Error::Invalid(format!(
            "version is taken from `{from}`, which must be relative to the mod directory"
        )));
    }
    Ok(path)
}

fn read_version(dir: &Path, from: &Path) -> Result<Version, Error> {
    let path = dir.join(from);
    match from.file_name().and_then(|name| name.to_str()) {
        Some(CARGO) => cargo_version(&path),
        Some(NPM) => npm_version(&path),
        _ => Err(Error::Invalid(format!(
            "version can only be taken from a {CARGO} or a {NPM}, not from `{}`",
            from.display()
        ))),
    }
}

fn npm_version(path: &Path) -> Result<Version, Error> {
    #[derive(Deserialize)]
    struct Package {
        version: Option<String>,
    }
    let package: Package =
        serde_json::from_str(&read(path)?).map_err(|e| invalid(path, &e.to_string()))?;
    let version = package.version.ok_or_else(|| no_version(path))?;
    parse_version(path, &version)
}

/// The version of the crate whose manifest is at `path`. Cargo is not asked for it, since those
/// who only run a project may not have it.
fn cargo_version(path: &Path) -> Result<Version, Error> {
    let manifest = read_cargo(path)?;
    let package = manifest.get("package");
    let version = package
        .and_then(|package| package.get("version"))
        .ok_or_else(|| no_version(path))?;
    if let Some(version) = version.as_str() {
        return parse_version(path, version);
    }
    if version.get("workspace").and_then(toml::Value::as_bool) != Some(true) {
        return Err(no_version(path));
    }

    let named = package
        .and_then(|package| package.get("workspace"))
        .and_then(toml::Value::as_str);
    let (root, workspace) = find_workspace(path, manifest.clone(), named)?;
    let version = workspace
        .get("package")
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .ok_or_else(|| invalid(&root, "it has no version under [workspace.package]"))?;
    parse_version(&root, version)
}

/// The manifest that has the workspace of the crate at `path`, and its `[workspace]`: the one in
/// the directory `named` by the crate, or else its own, or the first in the directories above.
fn find_workspace(
    path: &Path,
    manifest: toml::Table,
    named: Option<&str>,
) -> Result<(PathBuf, toml::Value), Error> {
    let take = |mut manifest: toml::Table| manifest.remove("workspace");
    let none = || {
        invalid(
            path,
            "it takes its version from a workspace, but is in none",
        )
    };
    let absolute = path.canonicalize().map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let dir = absolute.parent().ok_or_else(none)?;
    if let Some(named) = named {
        let root = dir.join(named).join(CARGO);
        let workspace = take(read_cargo(&root)?).ok_or_else(none)?;
        return Ok((root, workspace));
    }
    if let Some(workspace) = take(manifest) {
        return Ok((path.to_path_buf(), workspace));
    }
    for dir in dir.ancestors().skip(1) {
        let root = dir.join(CARGO);
        if root.is_file()
            && let Some(workspace) = take(read_cargo(&root)?)
        {
            return Ok((root, workspace));
        }
    }
    Err(none())
}

fn read_cargo(path: &Path) -> Result<toml::Table, Error> {
    read(path)?
        .parse()
        .map_err(|e: toml::de::Error| invalid(path, &e.to_string()))
}

fn read(path: &Path) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn parse_version(path: &Path, version: &str) -> Result<Version, Error> {
    Version::parse(version)
        .map_err(|e| invalid(path, &format!("`{version}` is not a semantic version: {e}")))
}

fn no_version(path: &Path) -> Error {
    invalid(path, "it has no version")
}

fn invalid(path: &Path, reason: &str) -> Error {
    Error::Invalid(format!(
        "cannot take the version from {}: {reason}",
        path.display()
    ))
}
