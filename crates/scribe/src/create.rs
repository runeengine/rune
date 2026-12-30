//! `scribe new` and `scribe init`: starting a mod.

use crate::Error;
use rmod::MANIFEST_FILE_NAME;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

/// The files of a new mod, a crate written with wasvy, by their paths in the mod directory.
///
/// `rmod.toml` is the last: if writing one before it fails, the directory is not a mod, and can
/// be tried again.
const TEMPLATE: [(&str, &str); 7] = [
    (".gitignore", include_str!("../template/gitignore.in")),
    ("Cargo.toml", include_str!("../template/Cargo.toml.in")),
    ("src/lib.rs", include_str!("../template/lib.rs.in")),
    ("wit/world.wit", include_str!("../template/wit/world.wit")),
    (
        "wit/deps/bevy-ecs.wit",
        include_str!("../template/wit/deps/bevy-ecs.wit"),
    ),
    (
        "wit/deps/wasvy-ecs.wit",
        include_str!("../template/wit/deps/wasvy-ecs.wit"),
    ),
    (MANIFEST_FILE_NAME, include_str!("../template/rmod.toml.in")),
];

/// A mod started by [`new_mod`] or [`init_mod`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedMod {
    pub name: String,
    /// Files of the template that were there already and were left as they are, relative to the
    /// mod directory.
    pub kept: Vec<PathBuf>,
}

/// Makes the directory `dir`, which must not be there yet, and starts a mod in it as
/// [`init_mod`] does.
pub fn new_mod(dir: &Path, name: Option<&str>) -> Result<CreatedMod, Error> {
    // Also for a link to nothing, which `exists` does not see.
    if dir.symlink_metadata().is_ok() {
        return Err(Error::AlreadyExists {
            path: dir.to_path_buf(),
        });
    }
    let absolute = std::path::absolute(dir).map_err(|e| io_error(dir, e))?;
    let name = mod_name(&absolute, name)?;
    fs::create_dir_all(dir).map_err(|e| io_error(dir, e))?;
    write_files(dir, name)
}

/// Starts a mod in the directory `dir`, named `name` or else as the directory: a crate that
/// [`build_mod`](crate::build_mod) builds. Files that are there are kept, and a directory that is
/// a mod already is refused.
pub fn init_mod(dir: &Path, name: Option<&str>) -> Result<CreatedMod, Error> {
    // `.` and `..` have no name of their own.
    let absolute = dir.canonicalize().map_err(|e| io_error(dir, e))?;
    if !absolute.is_dir() {
        return Err(io_error(dir, ErrorKind::NotADirectory.into()));
    }
    let name = mod_name(&absolute, name)?;
    write_files(dir, name)
}

/// `name`, or else the name of the directory `dir`, if a mod can have it.
fn mod_name(dir: &Path, name: Option<&str>) -> Result<String, Error> {
    let name = match name {
        Some(name) => name.to_owned(),
        None => dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    };
    if !rmod::is_valid_name(&name) {
        return Err(Error::InvalidName(name));
    }
    Ok(name)
}

/// The name of the crate of the mod `name`: the same without its scope, unless Cargo refuses it.
fn crate_name(name: &str) -> String {
    let (_, name) = rmod::split_scope(name);
    if name.starts_with(|c: char| c.is_ascii_lowercase()) {
        name.to_owned()
    } else {
        format!("mod_{name}")
    }
}

fn write_files(dir: &Path, name: String) -> Result<CreatedMod, Error> {
    let already_exists = || Error::AlreadyExists {
        path: dir.join(MANIFEST_FILE_NAME),
    };
    if dir.join(MANIFEST_FILE_NAME).symlink_metadata().is_ok() {
        return Err(already_exists());
    }

    let mut kept = Vec::new();
    for (file, contents) in TEMPLATE {
        // Mod names have nothing to escape in TOML or Rust.
        let contents = contents
            .replace("{{name}}", &name)
            .replace("{{file}}", rmod::split_scope(&name).1)
            .replace("{{crate}}", &crate_name(&name));
        if !create_file(&dir.join(file), &contents)? {
            if file == MANIFEST_FILE_NAME {
                return Err(already_exists());
            }
            kept.push(PathBuf::from(file));
        }
    }
    Ok(CreatedMod { name, kept })
}

/// Writes a new file, and the directories it is in, or returns `false` if there is one at `path`,
/// which is kept.
fn create_file(path: &Path, contents: &str) -> Result<bool, Error> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
    }
    match File::create_new(path).and_then(|mut file| file.write_all(contents.as_bytes())) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(io_error(path, e)),
    }
}

fn io_error(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crates_have_names_cargo_takes() {
        assert_eq!(crate_name("my-mod_2"), "my-mod_2");
        assert_eq!(crate_name("2d"), "mod_2d");
        assert_eq!(crate_name("-x"), "mod_-x");
    }
}
