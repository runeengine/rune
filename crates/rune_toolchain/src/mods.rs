//! The mods a front resolved for a project, as it gives them to the runtime: a file named on
//! the command line (`--mods <file>`), part of the front to runtime contract.
//!
//! ```toml
//! # Only for a project with scenes:
//! scenes = "/home/me/.rune/cache/runs/.../scenes.json"   # absolute
//!
//! [[mod]]
//! id = "physics"
//! version = "1.2.0"
//! dir = "/home/me/.rune/mods/physics/1.2.0-..."   # absolute
//! entry = "physics.wasm"                          # the component to load, relative to `dir`
//!
//! # Only for a mod that takes a config:
//! name = "@alice/physics"                         # the mod's own name
//! config = "/home/me/.rune/cache/runs/.../config/physics.json"   # absolute
//! ```
//!
//! Older runtimes, which do not know `scenes`, `name` and `config`, refuse a list with them. So they are only
//! written where they are needed, and other projects still run there. The runtime gives the JSON in the file of a
//! config to the mod as it is, and does not check it.
//!
//! The file of the scenes has all of them, by name, as JSON:
//!
//! ```json
//! {
//!   "main": [
//!     {
//!       "name": "boss",
//!       "rune": { "transform": { "position": [10, 0] } },
//!       "components": { "rune:component/@alice/enemies/enemy": { "speed": 5 } }
//!     }
//!   ]
//! }
//! ```
//!
//! Every field of an entity is optional. `rune` has components of Rune's own, and `components` those of mods, which
//! are given to them as they are. The runtime spawns what is in `main` before it loads any mod.
//!
//! Mods are loaded in the order listed. The runtime reads nothing else to find them: not
//! `rune.toml`, `rune.lock`, registries or the mod store.

use crate::Error;
use crate::store::write_atomic;
use semver::Version;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// A mod the runtime loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchMod {
    /// What the runtime calls the mod (see [`is_valid_mod_id`]): its key in `rune.toml`, or one that the
    /// front made up for a mod that only others depend on. No two are the same.
    pub id: String,
    /// The mod's own name, which it knows its config by. There if `config` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub version: Version,
    /// Absolute path of the mod directory.
    pub dir: PathBuf,
    /// Wasm component to load, relative to `dir` and inside it.
    pub entry: PathBuf,
    /// Absolute path of the mod's config, in JSON. There if the mod takes one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<PathBuf>,
}

/// The mods of a project, in the order they are loaded, and its scenes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModList {
    /// Absolute path of the project's scenes, in JSON. There if it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scenes: Option<PathBuf>,
    #[serde(default, rename = "mod")]
    pub mods: Vec<LaunchMod>,
}

/// Whether `id` can name a mod: non-empty, lowercase ASCII letters, digits, `_` and `-`, as
/// rmod names are, so that the runtime can use it in names of its own.
pub fn is_valid_mod_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

impl ModList {
    /// The list as the file holds it.
    pub fn to_toml(&self) -> String {
        toml::to_string(self).expect("mod lists serialize to TOML")
    }

    /// Reads and checks the list in `text`, read from `path` (for errors).
    pub fn from_toml(text: &str, path: &Path) -> Result<Self, Error> {
        let list: Self = toml::from_str(text).map_err(|source| Error::Parse {
            path: path.to_owned(),
            source,
        })?;
        list.validate().map_err(|message| Error::Invalid {
            path: path.to_owned(),
            message,
        })?;
        Ok(list)
    }

    /// Reads and checks the list in the file at `path`.
    pub fn read(path: &Path) -> Result<Self, Error> {
        let text = std::fs::read_to_string(path).map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })?;
        Self::from_toml(&text, path)
    }

    /// Writes the list to `path`, creating its directory, through a temporary file renamed
    /// into place: a runtime reading it, or another run writing it, never sees half of it.
    pub fn write(&self, path: &Path) -> Result<(), Error> {
        let io = |source| Error::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        write_atomic(path, self.to_toml().as_bytes()).map_err(io)
    }

    /// Checks what the runtime relies on: valid, distinct ids, absolute directories, entries
    /// inside them, absolute configs, each with the name of a mod of its own, and absolute scenes.
    pub fn validate(&self) -> Result<(), String> {
        if let Some(scenes) = self.scenes.as_ref().filter(|path| !path.is_absolute()) {
            return Err(format!(
                "the path of the scenes, {}, is not absolute",
                scenes.display()
            ));
        }
        for (i, module) in self.mods.iter().enumerate() {
            if !is_valid_mod_id(&module.id) {
                return Err(format!("`{}` cannot name a mod", module.id));
            }
            if self.mods[..i].iter().any(|other| other.id == module.id) {
                return Err(format!("mod `{}` is listed twice", module.id));
            }
            if !module.dir.is_absolute() {
                return Err(format!(
                    "the directory of mod `{}`, {}, is not absolute",
                    module.id,
                    module.dir.display()
                ));
            }
            let inside = module.entry.components().count() > 0
                && module
                    .entry
                    .components()
                    .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
            if !inside {
                return Err(format!(
                    "the entry of mod `{}`, {}, is not a relative path inside its directory",
                    module.id,
                    module.entry.display()
                ));
            }
            match (&module.name, &module.config) {
                (None, None) => {}
                (Some(name), Some(config)) => {
                    if self.mods[..i].iter().any(|m| m.name.as_ref() == Some(name)) {
                        return Err(format!("there are two configs for `{name}`"));
                    }
                    if !config.is_absolute() {
                        return Err(format!(
                            "the config of mod `{}`, {}, is not absolute",
                            module.id,
                            config.display()
                        ));
                    }
                }
                _ => {
                    return Err(format!(
                        "mod `{}` has only one of `name` and `config`",
                        module.id
                    ));
                }
            }
        }
        Ok(())
    }
}
