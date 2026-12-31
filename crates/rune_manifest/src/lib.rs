//! `rune.toml` and `rune.lock`, the manifest and lockfile of a Rune project, and what else Rune
//! has of its own in the formats of projects and mods.
//!
//! The formats are for any runtime: their data model is in the `rpak_manifest` crate, re-exported
//! here, and in `rmod_manifest`. Neither they nor `rmod` and `rpak` know Rune, whose tools give
//! them what is here.

pub use rpak_manifest::{
    DetailedModDependency, Error, LockError, LockedMod, Lockfile, Manifest, ModDependency, Project,
    ProjectFiles, Source, check_top_level, invalid_name,
};

use rmod::{Compat, NotForRuntime};
use semver::VersionReq;
use std::path::Path;

/// File name of the manifest inside a project directory.
pub const MANIFEST_FILE_NAME: &str = "rune.toml";

/// File name of the lockfile inside a project directory.
pub const LOCK_FILE_NAME: &str = "rune.lock";

/// Both of them, to pack and unpack rpaks with.
pub const PROJECT_FILES: ProjectFiles<'_> = ProjectFiles {
    manifest: MANIFEST_FILE_NAME,
    lock: LOCK_FILE_NAME,
};

/// What Rune is called among runtimes: in `[compat]` and `[runtime.<name>]` of projects and mods.
pub const RUNTIME_NAME: &str = "rune";

/// What the keywords start with that Rune adds to the JSON Schema of a mod's config. None of them
/// means anything yet, so all are refused.
pub const RESERVED_KEYWORDS: &[&str] = &["x-rune-"];

/// Reads `rune.toml` in the project directory `dir`. Whether the project is for Rune is not checked: see
/// [`project_versions`].
pub fn read_manifest(dir: impl AsRef<Path>) -> Result<Manifest, Error> {
    Manifest::from_path(dir.as_ref().join(MANIFEST_FILE_NAME))
}

/// Reads `rune.lock` in the project directory `dir`. A project without one has `None`.
pub fn read_lockfile(dir: impl AsRef<Path>) -> Result<Option<Lockfile>, LockError> {
    Lockfile::from_path(dir.as_ref().join(LOCK_FILE_NAME))
}

/// Writes `rune.lock` in the project directory `dir`.
pub fn write_lockfile(dir: impl AsRef<Path>, lockfile: &Lockfile) -> Result<(), LockError> {
    lockfile.write(dir.as_ref().join(LOCK_FILE_NAME))
}

/// The Rune versions a project works with (its `compat.rune`), which `rune run` picks a toolchain
/// by: `None` for any. Fails with [`Error::NotForRuntime`] if it is only for other runtimes.
pub fn project_versions(manifest: &Manifest) -> Result<Option<&VersionReq>, Error> {
    rune_versions(&manifest.compat).map_err(Error::NotForRuntime)
}

/// The Rune versions that what has `compat`, a mod or a project, works with: `None` for any. Fails if
/// it is only for other runtimes.
pub fn rune_versions(compat: &Compat) -> Result<Option<&VersionReq>, NotForRuntime> {
    compat.versions(RUNTIME_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_hello_world_example() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/projects/hello_world");
        let manifest = read_manifest(dir).unwrap();
        assert_eq!(manifest.project.name, "hello_world");
        assert_eq!(
            manifest.mods["minimal_mod"].path(),
            Some(Path::new("../../mods/minimal_mod"))
        );
    }

    #[test]
    fn a_project_is_for_rune_if_it_does_not_say_otherwise() {
        let read = |compat: &str| {
            format!("[project]\nname = \"a\"\nversion = \"0.1.0\"\n[compat]\n{compat}")
                .parse::<Manifest>()
                .unwrap()
        };
        assert_eq!(project_versions(&read("")).unwrap(), None);
        assert_eq!(
            project_versions(&read("rune = \"0.3\"\nother = \"1\"")).unwrap(),
            Some(&VersionReq::parse("0.3").unwrap())
        );
        assert_eq!(
            project_versions(&read("other = \"1\""))
                .unwrap_err()
                .to_string(),
            "the project works with `other`, not with `rune`"
        );
    }

    #[test]
    fn a_project_may_have_a_lockfile() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_lockfile(dir.path()).unwrap(), None);
        write_lockfile(dir.path(), &Lockfile::default()).unwrap();
        assert!(dir.path().join("rune.lock").is_file());
        assert_eq!(
            read_lockfile(dir.path()).unwrap(),
            Some(Lockfile::default())
        );
    }
}
