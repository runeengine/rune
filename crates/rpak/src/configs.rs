//! Finding the configs that a project gives its mods, `config/<alias>.toml`, and its scenes,
//! `scenes/<name>.toml`.

use crate::Error;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Directory of a project, and of an archive, that holds the configs of its mods.
pub const CONFIG_DIR: &str = "config";

/// Directory of a project, and of an archive, that holds its scenes.
pub const SCENES_DIR: &str = "scenes";

/// Ending of the files in both.
const EXTENSION: &str = ".toml";

/// Whether what is called `name` was left in a directory by a system or an editor.
fn is_left_behind(name: &str) -> bool {
    name.starts_with('.') || name == "Thumbs.db" || name == "desktop.ini"
}

/// The configs in the project directory `dir`, by the aliases of the mods they are for: the
/// contents of the files, which are not looked into. `mods` has the aliases of the project's mods,
/// and whether each takes a config.
///
/// Anything in the directory that is not a config of one of them is an error, since most likely
/// its name is mistyped. Only hidden files, `Thumbs.db` and `desktop.ini` are passed over.
pub fn read_configs(
    dir: impl AsRef<Path>,
    mods: &BTreeMap<&str, bool>,
) -> Result<BTreeMap<String, String>, Error> {
    let mut configs = BTreeMap::new();
    for (name, path) in files(&dir.as_ref().join(CONFIG_DIR))? {
        let alias = alias(&name)?;
        check_alias(alias, mods.get(alias).copied())?;
        configs.insert(alias.to_owned(), read(&path)?);
    }
    Ok(configs)
}

/// The scenes in the project directory `dir`, by their names: the contents of the files, which are not looked into.
///
/// Anything else in the directory is an error, as for [`read_configs`].
pub fn read_scenes(dir: impl AsRef<Path>) -> Result<BTreeMap<String, String>, Error> {
    let mut scenes = BTreeMap::new();
    for (name, path) in files(&dir.as_ref().join(SCENES_DIR))? {
        scenes.insert(scene_name(&name)?.to_owned(), read(&path)?);
    }
    Ok(scenes)
}

fn read(path: &Path) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

/// The names and paths of what is in `dir`, sorted, but for what was left behind there. None if it is missing.
fn files(dir: &Path) -> Result<Vec<(String, PathBuf)>, Error> {
    let error = |source| Error::Io {
        path: dir.to_owned(),
        source,
    };
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(error)?,
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(error)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_left_behind(&name) {
            files.push((name, entry.path()));
        }
    }
    // The same error each time, if there are several.
    files.sort();
    Ok(files)
}

/// The path of the config for the mod `alias`, in a project directory or an archive.
pub fn config_path(alias: &str) -> String {
    format!("{CONFIG_DIR}/{alias}{EXTENSION}")
}

/// The path of the scene `name`, in a project directory or an archive.
pub fn scene_path(name: &str) -> String {
    format!("{SCENES_DIR}/{name}{EXTENSION}")
}

/// The name of the scene that the file `name` in [`SCENES_DIR`] is.
pub(crate) fn scene_name(name: &str) -> Result<&str, Error> {
    let scene = name.strip_suffix(EXTENSION).unwrap_or_default();
    check_scene_name(scene).map_err(|_| {
        Error::Scene(format!(
            "`{SCENES_DIR}/{}` is not named `<name>{EXTENSION}`, with lowercase letters, digits, `_` and `-`",
            name.escape_debug()
        ))
    })?;
    Ok(scene)
}

/// Checks that a scene can be called `name`.
pub(crate) fn check_scene_name(name: &str) -> Result<(), Error> {
    if rmod::is_valid_bare_name(name) {
        Ok(())
    } else {
        Err(Error::Scene(format!("a scene cannot be called {name:?}")))
    }
}

/// The alias of the mod that the file `name` in [`CONFIG_DIR`] is for.
pub(crate) fn alias(name: &str) -> Result<&str, Error> {
    name.strip_suffix(EXTENSION).ok_or_else(|| {
        Error::Config(format!(
            "`{CONFIG_DIR}/{}` is not named `<alias of a mod>{EXTENSION}`",
            name.escape_debug()
        ))
    })
}

/// Checks that a project can have a config for `alias`. `takes_config` says whether that mod takes
/// one, if there is such a mod.
pub(crate) fn check_alias(alias: &str, takes_config: Option<bool>) -> Result<(), Error> {
    let reason = match takes_config {
        Some(true) => return Ok(()),
        Some(false) => "takes no config",
        None => "is not in [mods]",
    };
    let alias = alias.escape_debug();
    Err(Error::Config(format!(
        "{CONFIG_DIR}/{alias}{EXTENSION}: the mod `{alias}` {reason}"
    )))
}
