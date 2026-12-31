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

use rmod::{AssetKeyword, Compat, CompatError, Keywords};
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

/// The keywords that Rune adds to the JSON Schema of a mod's config. `x-rune-asset` says that a string
/// is an asset (see [`check_asset`]). All others that start with `x-rune-` are refused.
pub const CONFIG_KEYWORDS: Keywords<'_> = Keywords {
    reserved: &["x-rune-"],
    asset: Some(AssetKeyword {
        name: "x-rune-asset",
        kinds: &[IMAGE, FILE],
    }),
};

/// The kind of assets that are images.
const IMAGE: &str = "image";
/// The kind of assets that can be anything.
const FILE: &str = "file";

/// How the names of images end, in lower case: what the runtime reads (`image_formats` of `rune`).
const IMAGE_EXTENSIONS: &[&str] = &["png", "bmp", "gif", "jpg", "jpeg", "webp"];

/// Checks that `path`, a string in a config, can be that of an asset of `kind`, one of those in
/// [`CONFIG_KEYWORDS`], and says why not. Whether there is such an asset is not checked.
pub fn check_asset(kind: &str, path: &str) -> Result<(), String> {
    rmod::check_path(path).map_err(|e| format!("the path `{path}` of an asset {e}"))?;
    // Bevy takes what comes after it for a part of the asset.
    if path.contains('#') {
        return Err(format!(
            "the path `{path}` of an asset must not contain `#`"
        ));
    }
    let extension = Path::new(path).extension().unwrap_or_default();
    let is = |known: &&str| extension.eq_ignore_ascii_case(known);
    if kind == IMAGE && !IMAGE_EXTENSIONS.iter().any(is) {
        return Err(format!(
            "`{path}` is not an image: its name must end in .{}",
            IMAGE_EXTENSIONS.join(", .")
        ));
    }
    Ok(())
}

/// Reads `rune.toml` in the project directory `dir`. Fails with [`Error::Compat`] if what it says of
/// Rune in `[compat]` is not versions, but not if it is only for other runtimes.
pub fn read_manifest(dir: impl AsRef<Path>) -> Result<Manifest, Error> {
    let manifest = Manifest::from_path(dir.as_ref().join(MANIFEST_FILE_NAME))?;
    check_compat(&manifest.compat).map_err(Error::Compat)?;
    Ok(manifest)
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
/// by: `None` for any. Fails with [`Error::Compat`] if it is only for other runtimes.
pub fn project_versions(manifest: &Manifest) -> Result<Option<VersionReq>, Error> {
    manifest.versions_of(RUNTIME_NAME)
}

/// The Rune versions a mod with `compat` works with: `None` for any. Fails if it is only for other
/// runtimes.
pub fn mod_versions(compat: &Compat) -> Result<Option<VersionReq>, CompatError> {
    compat.versions_of(RUNTIME_NAME)
}

/// Checks that `compat`, of a project or mod, says of Rune, if anything, which versions will do.
pub fn check_compat(compat: &Compat) -> Result<(), CompatError> {
    match compat.versions_of(RUNTIME_NAME) {
        Ok(_) | Err(CompatError::OtherRuntimes { .. }) => Ok(()),
        Err(e) => Err(e),
    }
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
    fn what_is_said_of_rune_has_to_be_versions() {
        let dir = tempfile::tempdir().unwrap();
        let read = |compat: &str| {
            let manifest =
                format!("[project]\nname = \"a\"\nversion = \"0.1.0\"\n[compat]\n{compat}");
            std::fs::write(dir.path().join("rune.toml"), manifest).unwrap();
            read_manifest(dir.path())
        };
        let manifest = read("rune = \"0.3\"\nother = \"stone age\"").unwrap();
        assert_eq!(
            project_versions(&manifest).unwrap(),
            Some(VersionReq::parse("0.3").unwrap())
        );
        let other = read("other = \"stone age\"").unwrap();
        assert_eq!(
            project_versions(&other).unwrap_err().to_string(),
            "the project works with `other`, not with `rune`"
        );
        let error = read("rune = \"new\"").unwrap_err().to_string();
        assert!(error.contains("`rune` \"new\", which is not"), "{error}");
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

    #[test]
    fn assets_are_checked_by_path_and_kind() {
        for path in ["a.png", "img/a.b.JPG", "\u{f6} 1.webp"] {
            assert_eq!(check_asset(IMAGE, path), Ok(()), "{path}");
        }
        assert_eq!(check_asset(FILE, "data/a"), Ok(()));
        check_asset(FILE, "../a").unwrap_err();
        for (path, expected) in [
            ("../a.png", "relative"),
            ("/a.png", "relative"),
            ("rmod-ui://a.png", "must not contain"),
            ("a#b.png", "`#`"),
            ("a.ogg", "is not an image"),
            ("png", "is not an image"),
            ("", "relative"),
        ] {
            let error = check_asset(IMAGE, path).unwrap_err();
            assert!(error.contains(expected), "{path}: {error}");
        }
    }
}
