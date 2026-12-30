//! `rune new --template`: starting a project from one in a Git repository.

use crate::project;
use rune_manifest::{MANIFEST_FILE_NAME, Manifest};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;
use toml_edit::{DocumentMut, Item, TableLike, Value};

/// Makes the directory `dir`, which must not be there yet, and copies the project in the Git
/// repository `source` into it, as it is at `tag` or else at its default branch, without its
/// history. Only the project's name is changed: to `name`, or else to the directory's. Returns it.
///
/// Nothing of the template is run.
pub fn new(
    dir: &Path,
    name: Option<&str>,
    source: &str,
    tag: Option<&str>,
    quiet: bool,
) -> Result<String, String> {
    let name = project::new_project_name(dir, name)?;
    // Removes what it made if it fails.
    clone(&repository(source)?, tag, dir, quiet)?;
    if let Err(e) = make_project(dir, &name) {
        // It was not there before, so there is only the clone in it.
        return Err(match fs::remove_dir_all(dir) {
            Ok(()) => e,
            Err(remove) => format!("{e}\ncannot remove {}: {remove}", dir.display()),
        });
    }
    if dir.join(".gitmodules").is_file() {
        eprintln!("warning: the template has Git submodules, which were not copied");
    }
    Ok(name)
}

/// What to have Git clone for the template `source`: `OWNER/REPO` is on GitHub, and anything else
/// is a URL or path, given to Git as it is.
fn repository(source: &str) -> Result<String, String> {
    let is_name = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['.', '-'])
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    if let Some((owner, repo)) = source.split_once('/')
        && is_name(owner)
        && is_name(repo)
    {
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        return Ok(format!("https://github.com/{owner}/{repo}.git"));
    }
    if !source.contains(['/', '\\', ':']) {
        return Err(format!(
            "`{}` is not a template: give OWNER/REPO on GitHub, or the URL or path of a Git \
             repository",
            crate::rpak::printable(source)
        ));
    }
    Ok(source.to_owned())
}

fn clone(repository: &str, tag: Option<&str>, dir: &Path, quiet: bool) -> Result<(), String> {
    let mut git = Command::new("git");
    git.args(["-c", "advice.detachedHead=false", "clone", "--depth=1"]);
    // Without the hooks Git would copy from the user's own template of repositories.
    git.arg("--template=");
    if quiet {
        git.arg("--quiet");
    }
    if let Some(tag) = tag {
        git.arg(format!("--branch={tag}"));
    }
    git.arg("--").arg(repository).arg(dir);
    // Set when `rune` is run by a Git hook, for the repository of the hook.
    for variable in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        git.env_remove(variable);
    }
    // Git says itself what goes wrong, and may ask for a password.
    match git.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err("Git could not clone the template".to_owned()),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            Err("--template needs Git, which was not found: install it first".to_owned())
        }
        Err(e) => Err(format!("cannot run Git: {e}")),
    }
}

/// Makes the clone in `dir` a project of its own, named `name`.
fn make_project(dir: &Path, name: &str) -> Result<(), String> {
    let path = dir.join(MANIFEST_FILE_NAME);
    // Not a link either: writing to it would change a file outside of the project.
    if !path.symlink_metadata().is_ok_and(|file| file.is_file()) {
        return Err(format!(
            "the template is not a Rune project: it has no {MANIFEST_FILE_NAME} at its root"
        ));
    }
    let invalid = |e: &dyn std::fmt::Display| format!("the template's {MANIFEST_FILE_NAME}: {e}");
    let contents = fs::read_to_string(&path).map_err(|e| invalid(&e))?;
    contents.parse::<Manifest>().map_err(|e| invalid(&e))?;
    let renamed = rename(&contents, name).map_err(|e| invalid(&e))?;
    fs::write(&path, renamed).map_err(|e| format!("cannot write {}: {e}", path.display()))?;

    let git = dir.join(".git");
    fs::remove_dir_all(&git).map_err(|e| format!("cannot remove {}: {e}", git.display()))
}

/// `manifest` with the project named `name`, and otherwise as it was, comments included.
fn rename(manifest: &str, name: &str) -> Result<String, String> {
    let mut document: DocumentMut = manifest.parse().map_err(|e| format!("{e}"))?;
    let value = document
        .get_mut("project")
        .and_then(Item::as_table_like_mut)
        .and_then(|project: &mut dyn TableLike| project.get_mut("name"))
        .and_then(Item::as_value_mut)
        .ok_or("it does not name the project")?;
    let decor = value.decor().clone();
    *value = Value::from(name);
    *value.decor_mut() = decor;
    Ok(document.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_and_repo_are_on_github() {
        for source in ["runeengine/a.template", "runeengine/a.template.git"] {
            assert_eq!(
                repository(source).unwrap(),
                "https://github.com/runeengine/a.template.git"
            );
        }
    }

    #[test]
    fn other_repositories_are_for_git() {
        for source in [
            "https://git.example.com/foo/bar",
            "git@github.com:foo/bar.git",
            "./foo",
            "../foo",
            "/foo/bar",
            r"C:\foo",
        ] {
            assert_eq!(repository(source).unwrap(), source);
        }
        for source in ["", "foo", "--foo"] {
            assert!(repository(source).is_err(), "{source}");
        }
    }

    #[test]
    fn only_the_name_changes() {
        let manifest = "# About\n[project]\nname = 'old' # its name\nversion = \"1.0.0\"\n\n\
                        [mods]\nname = \"1\"\n";
        assert_eq!(
            rename(manifest, "My Game").unwrap(),
            manifest.replace("'old'", "\"My Game\"")
        );
        assert_eq!(
            rename("project = { name = \"old\", version = \"1.0.0\" }\n", "new").unwrap(),
            "project = { name = \"new\", version = \"1.0.0\" }\n"
        );
    }
}
