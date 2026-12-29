//! `cargo xtask build-mod`: builds the mods in `examples`, whose components are not
//! committed.
//!
//! Each mod is a crate of its own, outside the workspace, in the mod directory it is built for. It
//! is compiled to a wasm component for `wasm32-wasip2`, which is copied next to its `rmod.toml`.

use crate::Result;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The target mods are built for.
pub const TARGET: &str = "wasm32-wasip2";

const EXAMPLES: &str = "examples";

/// What is read of an `rmod.toml`.
#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "mod")]
    module: Module,
}

#[derive(Deserialize)]
struct Module {
    entry: String,
}

/// The repository this was built in. Git is not asked: in the containers of CI it refuses, as the
/// checkout belongs to another user.
pub fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("this crate is in `crates`")
}

/// Builds the mods in the directories `dirs`, or without any, all those in `examples` of the
/// clone at `root`.
pub fn build_mods(root: &Path, dirs: &[PathBuf]) -> Result<()> {
    let examples;
    let dirs = if dirs.is_empty() {
        examples = example_mods(root)?;
        &examples
    } else {
        dirs
    };
    for dir in dirs {
        let component = build_mod(root, dir)?;
        println!("built {}", component.display());
    }
    Ok(())
}

/// Builds the mod in the directory `dir`, and returns where its component is.
pub fn build_mod(root: &Path, dir: &Path) -> Result<PathBuf> {
    let manifest_path = dir.join("rmod.toml");
    let manifest = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("cannot read {}: {e}", manifest_path.display()))?;
    let manifest: Manifest =
        toml::from_str(&manifest).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let entry = manifest.module.entry;

    // Shared with the workspace, so that mods have what they are made of in common, and CI
    // caches it.
    let target_dir = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => root.join("target"),
    };
    let crate_manifest = dir.join("Cargo.toml");
    let status = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["build", "--locked", "--release", "--target", TARGET])
        .arg("--manifest-path")
        .arg(&crate_manifest)
        .arg("--target-dir")
        .arg(&target_dir)
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    if !status.success() {
        return Err(format!("building {} failed ({status})", crate_manifest.display()).into());
    }

    // Named by the crate, as the entry has to be.
    let built = target_dir.join(TARGET).join("release").join(&entry);
    let component = dir.join(&entry);
    fs::copy(&built, &component).map_err(|e| {
        format!(
            "cannot copy {} to {}: {e}",
            built.display(),
            component.display()
        )
    })?;
    Ok(component)
}

/// The directories of the mods in `examples/mods` and `examples/projects/<project>/mods`, sorted.
fn example_mods(root: &Path) -> Result<Vec<PathBuf>> {
    let examples = root.join(EXAMPLES);
    let mut parents = vec![examples.join("mods")];
    for project in fs::read_dir(examples.join("projects"))? {
        let dir = project?.path().join("mods");
        if dir.is_dir() {
            parents.push(dir);
        }
    }
    let mut mods = Vec::new();
    for parent in parents {
        for module in fs::read_dir(parent)? {
            let module = module?.path();
            if module.join("Cargo.toml").is_file() {
                mods.push(module);
            }
        }
    }
    mods.sort();
    Ok(mods)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_mods_of_examples() {
        let root = repository();
        let examples = root.join(EXAMPLES);
        let mods = example_mods(root).unwrap();
        for module in ["mods/minimal_mod", "projects/hello_web/mods/spinner"] {
            assert!(mods.contains(&examples.join(module)), "{mods:?}");
        }
    }
}
