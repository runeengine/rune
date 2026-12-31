//! Finding the configs that a project gives its mods: `config/<alias>.toml`.

use crate::Error;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// Directory of a project, and of an archive, that holds the configs of its mods.
pub const CONFIG_DIR: &str = "config";

/// Ending of the files in [`CONFIG_DIR`].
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
    let dir = dir.as_ref().join(CONFIG_DIR);
    let error = |path: &Path, source| Error::Io {
        path: path.to_owned(),
        source,
    };
    let mut configs = BTreeMap::new();
    let entries = match std::fs::read_dir(&dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(configs),
        entries => entries.map_err(|e| error(&dir, e))?,
    };
    let mut paths = Vec::new();
    for entry in entries {
        paths.push(entry.map_err(|e| error(&dir, e))?.path());
    }
    // The same error each time, if there are several.
    paths.sort();
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if is_left_behind(&name) {
            continue;
        }
        let alias = alias(&name)?;
        check_alias(alias, mods.get(alias).copied())?;
        let config = std::fs::read_to_string(&path).map_err(|e| error(&path, e))?;
        configs.insert(alias.to_owned(), config);
    }
    Ok(configs)
}

/// The path of the config for the mod `alias`, in a project directory or an archive.
pub fn config_path(alias: &str) -> String {
    format!("{CONFIG_DIR}/{alias}{EXTENSION}")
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
