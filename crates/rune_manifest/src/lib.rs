//! `rune.toml` and `rune.lock`, the manifest and lockfile of a Rune project, and what else Rune
//! has of its own in the formats of projects and mods.
//!
//! The formats are for any runtime: their data model is in the `rpak_manifest` crate, re-exported
//! here, and in `rmod_manifest`. Neither they nor `rmod` and `rpak` know Rune, whose tools give
//! them what is here.

mod feature;
mod scene;

pub use feature::{
    Feature, Features, check_runtime_table, required_features, scene_features, undeclared_features,
};
pub use rpak_manifest::{
    DetailedModDependency, Error, LockError, LockedMod, Lockfile, Manifest, ModDependency, Project,
    ProjectFiles, Scene, Source, check_top_level, invalid_name,
};
pub use scene::{COMPONENTS, component_name, scenes_to_json};

use rmod::{AssetKeyword, Compat, Keywords, NotForRuntime};
use semver::VersionReq;
use std::collections::BTreeSet;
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

/// How the names of images end, in lower case: what the runtime reads (`render` of `rune`).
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

/// What the runtime calls each of `mods`, which are given by the alias that the project has for it, if it
/// declares it, and by its own name. That is the alias, or else one that is made of the name, as in
/// `alice-physics` of `@alice/physics`, with a number if that is taken. No two are the same.
pub fn mod_ids<'a>(mods: impl IntoIterator<Item = (Option<&'a str>, &'a str)>) -> Vec<String> {
    let mods: Vec<_> = mods.into_iter().collect();
    let mut taken: BTreeSet<String> = mods
        .iter()
        .filter_map(|(alias, _)| alias.map(str::to_owned))
        .collect();
    let id = |(alias, name): (Option<&str>, &str)| {
        if let Some(alias) = alias {
            return alias.to_owned();
        }
        let base = match rmod::split_scope(name) {
            (Some(scope), bare) => format!("{scope}-{bare}"),
            (None, bare) => bare.to_owned(),
        };
        let mut id = base.clone();
        for number in 2.. {
            if taken.insert(id.clone()) {
                break;
            }
            id = format!("{base}-{number}");
        }
        id
    };
    mods.into_iter().map(id).collect()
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
    fn every_mod_has_an_id_of_its_own() {
        let ids = mod_ids([
            (Some("bob-ui"), "@alice/ui"),
            (Some("ui"), "other"),
            (None, "@alice/physics"),
            (None, "@bob/ui"),
            (None, "ui"),
            (None, "ui-2"),
        ]);
        let expected = [
            "bob-ui",
            "ui",
            "alice-physics",
            "bob-ui-2",
            "ui-2",
            "ui-2-2",
        ];
        assert_eq!(ids, expected);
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
