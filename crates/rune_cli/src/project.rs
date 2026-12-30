//! `rune new` and `rune init`: starting a project.

use rune_manifest::MANIFEST_FILE_NAME;
use semver::Version;
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;

const GITIGNORE: &str = "# Made by `rune pack`\n*.rpak\n";

/// [`new`] or [`init`].
pub type Create = fn(&Path, Option<&str>, Option<&Version>) -> Result<String, String>;

/// Makes the directory `dir`, which must not be there yet, and starts a project in it as
/// [`init`] does. Returns the project's name.
pub fn new(dir: &Path, name: Option<&str>, rune: Option<&Version>) -> Result<String, String> {
    let name = new_project_name(dir, name)?;
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    write_files(dir, &name, rune)?;
    Ok(name)
}

/// The name of a project to start in the directory `dir`, which must not be there yet: `name`, or
/// else the directory's.
pub fn new_project_name(dir: &Path, name: Option<&str>) -> Result<String, String> {
    // Also for a link to nothing, which `exists` does not see.
    if dir.symlink_metadata().is_ok() {
        return Err(format!(
            "{} already exists: to start a project in a directory that is there, use `rune init`",
            dir.display()
        ));
    }
    let absolute =
        std::path::absolute(dir).map_err(|e| format!("invalid path {}: {e}", dir.display()))?;
    project_name(&absolute, name)
}

/// Starts a project in the directory `dir`, named `name` or else as the directory, which works
/// with the Rune version `rune`, or with any. Files that are there are kept, and a directory that
/// is a project already is refused. Returns the project's name.
pub fn init(dir: &Path, name: Option<&str>, rune: Option<&Version>) -> Result<String, String> {
    if !dir.is_dir() {
        return Err(format!(
            "{} is not a directory: to make one, use `rune new`",
            dir.display()
        ));
    }
    // `.` and `..` have no name of their own.
    let absolute = dir
        .canonicalize()
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    let name = project_name(&absolute, name)?;
    write_files(dir, &name, rune)?;
    Ok(name)
}

/// Whether `name` can be part of a file name, as it is in that of the project's rpak.
pub fn fits_file_name(name: &str) -> bool {
    !name.contains(|c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c))
}

/// `name`, or else the name of the directory `dir`, if a project can have it.
fn project_name(dir: &Path, name: Option<&str>) -> Result<String, String> {
    let name = match name {
        Some(name) => name,
        None => dir
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("the directory's name cannot name the project: give one with --name")?,
    };
    if name.trim().is_empty() || !fits_file_name(name) {
        return Err(format!(
            "`{}` cannot name a project, as it cannot be part of a file name: give another with \
             --name",
            crate::rpak::printable(name)
        ));
    }
    Ok(name.to_owned())
}

/// The `rune.toml` of a new project. `name` [fits a file name](fits_file_name), so it has nothing
/// to escape in TOML.
fn manifest(name: &str, rune: Option<&Version>) -> String {
    let rune = rune.map_or(String::new(), |version| format!("rune = \"{version}\"\n"));
    format!(
        "[project]\n\
         name = \"{name}\"\n\
         version = \"0.1.0\"\n\
         {rune}\n\
         [mods]\n\
         # The mods the project is made of, from a registry or a local directory:\n\
         # physics = \"@alice/physics@1.2\"\n\
         # my_mod = {{ path = \"mods/my_mod\" }}\n"
    )
}

fn write_files(dir: &Path, name: &str, rune: Option<&Version>) -> Result<(), String> {
    let manifest_path = dir.join(MANIFEST_FILE_NAME);
    let is_project = || format!("{} already exists", manifest_path.display());
    if manifest_path.symlink_metadata().is_ok() {
        return Err(is_project());
    }

    let assets = dir.join("assets");
    fs::create_dir_all(&assets).map_err(|e| format!("cannot create {}: {e}", assets.display()))?;
    create_file(&dir.join(".gitignore"), GITIGNORE)?;
    // Last: if anything before it fails, the directory is not a project, and can be tried again.
    if !create_file(&manifest_path, &manifest(name, rune))? {
        return Err(is_project());
    }
    Ok(())
}

/// Writes a new file, or returns `false` if there is one at `path`, which is kept.
fn create_file(path: &Path, contents: &str) -> Result<bool, String> {
    match File::create_new(path).and_then(|mut file| file.write_all(contents.as_bytes())) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(format!("cannot write {}: {e}", path.display())),
    }
}
