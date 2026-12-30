//! `rune new --template`: starting a project from one in a Git repository.

use crate::project;
use rune_manifest::{MANIFEST_FILE_NAME, Manifest};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use toml_edit::{DocumentMut, Item, TableLike, Value};

/// What [`new`] copies.
pub struct Template<'a> {
    /// The Git repository: `OWNER/REPO` or `OWNER/REPO/DIR` on GitHub, or a URL or path.
    pub source: &'a str,
    /// The directory of the project in the repository, if `source` does not name it. Defaults to
    /// its root.
    pub dir: Option<&'a str>,
    /// Defaults to the default branch.
    pub tag: Option<&'a str>,
}

/// Makes the directory `dir`, which must not be there yet, and copies the project `template` into
/// it, without its history or the rest of its repository. Only what the project is called is changed: it
/// is named `name`, or else as the directory, and loses its title. Returns the name.
///
/// Nothing of the template is run.
pub fn new(
    dir: &Path,
    name: Option<&str>,
    template: &Template,
    quiet: bool,
) -> Result<String, String> {
    let name = project::new_project_name(dir, name)?;
    let (repository, subdirectory) = locate(template.source, template.dir)?;
    // Removes what it made if it fails.
    clone(&repository, template.tag, dir, quiet)?;
    if let Err(e) = make_project(dir, &subdirectory, &name) {
        // It was not there before, so there is only the clone in it.
        return Err(match fs::remove_dir_all(dir) {
            Ok(()) => e,
            Err(remove) => format!("{e}\ncannot remove {}: {remove}", dir.display()),
        });
    }
    Ok(name)
}

/// What to have Git clone for the template `source`, and the directory of the project in it, which
/// is empty for its root. `OWNER/REPO` is on GitHub, with the directory after it unless it is
/// `dir`, and anything else is a URL or path, given to Git as it is.
fn locate(source: &str, dir: Option<&str>) -> Result<(String, PathBuf), String> {
    let subdirectory = PathBuf::from(dir.unwrap_or_default());
    if !subdirectory
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return Err(format!(
            "`{}` is not a directory in the template's repository",
            crate::rpak::printable(&subdirectory.to_string_lossy())
        ));
    }
    let is_name = |part: &str| {
        !part.is_empty()
            && !part.starts_with(['.', '-'])
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    let parts: Vec<&str> = source.split('/').collect();
    if let [owner, repo, inner @ ..] = parts.as_slice()
        && parts.iter().all(|part| is_name(part))
    {
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        let repository = format!("https://github.com/{owner}/{repo}.git");
        return match (inner.is_empty(), dir) {
            (true, _) => Ok((repository, subdirectory)),
            (false, None) => Ok((repository, inner.iter().collect())),
            (false, Some(_)) => Err(format!(
                "`{source}` names a directory already: leave out --dir"
            )),
        };
    }
    if !source.contains(['/', '\\', ':']) {
        return Err(format!(
            "`{}` is not a template: give OWNER/REPO or OWNER/REPO/DIR on GitHub, or the URL or path of a Git \
             repository",
            crate::rpak::printable(source)
        ));
    }
    Ok((source.to_owned(), subdirectory))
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

/// Makes the clone in `dir` the project that is in its `subdirectory`, named `name`.
fn make_project(dir: &Path, subdirectory: &Path, name: &str) -> Result<(), String> {
    // Links are not followed: they can lead out of the repository.
    let mut project = dir.to_path_buf();
    for part in subdirectory {
        project.push(part);
        if !project.symlink_metadata().is_ok_and(|file| file.is_dir()) {
            return Err(format!(
                "the template's repository has no directory `{}`{}",
                subdirectory.display(),
                others(dir)
            ));
        }
    }
    let path = project.join(MANIFEST_FILE_NAME);
    if !is_file(&path) {
        let place = if project == dir {
            "at its root".to_owned()
        } else {
            format!("in `{}`", subdirectory.display())
        };
        return Err(format!(
            "the template is not a Rune project: it has no {MANIFEST_FILE_NAME} {place}{}",
            others(dir)
        ));
    }
    let invalid = |e: &dyn std::fmt::Display| format!("the template's {MANIFEST_FILE_NAME}: {e}");
    let contents = fs::read_to_string(&path).map_err(|e| invalid(&e))?;
    let manifest: Manifest = contents.parse().map_err(|e| invalid(&e))?;
    for (alias, module) in &manifest.mods {
        if let Some(path) = module.path()
            && !stays_inside(path)
        {
            return Err(invalid(&format!(
                "the mod `{alias}` is outside of the template, at {}",
                path.display()
            )));
        }
    }
    let renamed = rename(&contents, name).map_err(|e| invalid(&e))?;
    fs::write(&path, renamed).map_err(|e| format!("cannot write {}: {e}", path.display()))?;

    if has_submodules(dir, subdirectory) {
        eprintln!("warning: the template has Git submodules, which were not copied");
    }
    if project == dir {
        let git = dir.join(".git");
        return fs::remove_dir_all(&git)
            .map_err(|e| format!("cannot remove {}: {e}", git.display()));
    }
    keep_only(&project, dir)
}

/// Whether there is a file at `path`, and not a link: writing to one would change a file outside
/// of the project.
fn is_file(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|file| file.is_file())
}

/// Says which directories at the root of the clone in `dir` are projects, if any.
fn others(dir: &Path) -> String {
    let mut projects: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| is_file(&entry.path().join(MANIFEST_FILE_NAME)))
        .map(|entry| crate::rpak::printable(&entry.file_name().to_string_lossy()))
        .collect();
    if projects.is_empty() {
        return String::new();
    }
    projects.sort();
    format!("; its templates are in: {}", projects.join(", "))
}

/// Whether `path`, relative to a directory, does not lead out of it.
fn stays_inside(path: &Path) -> bool {
    let mut depth = 0_usize;
    path.components().all(|part| match part {
        Component::Normal(_) => {
            depth += 1;
            true
        }
        Component::CurDir => true,
        Component::ParentDir => match depth.checked_sub(1) {
            Some(parent) => {
                depth = parent;
                true
            }
            None => false,
        },
        Component::Prefix(_) | Component::RootDir => false,
    })
}

/// Whether the clone in `dir` has submodules in its `subdirectory`.
fn has_submodules(dir: &Path, subdirectory: &Path) -> bool {
    let modules = fs::read_to_string(dir.join(".gitmodules")).unwrap_or_default();
    modules
        .lines()
        .filter_map(|line| line.split_once('='))
        .any(|(key, path)| key.trim() == "path" && Path::new(path.trim()).starts_with(subdirectory))
}

/// Replaces `dir` with the directory `inner` in it.
fn keep_only(inner: &Path, dir: &Path) -> Result<(), String> {
    let error = |e| format!("cannot move {} to {}: {e}", inner.display(), dir.display());
    let mut file_name = std::ffi::OsString::from(format!(".rune-new-{}-", std::process::id()));
    file_name.push(dir.file_name().unwrap_or_default());
    // Beside it, so that moving is only renaming.
    let aside = dir.with_file_name(file_name);
    fs::rename(inner, &aside).map_err(error)?;
    fs::remove_dir_all(dir)
        .and_then(|()| fs::rename(&aside, dir))
        .map_err(|e| {
            // The caller removes `dir`.
            let _ = fs::remove_dir_all(&aside);
            error(e)
        })
}

/// `manifest` with the project named `name` and without a title, which was the template's, and
/// otherwise as it was, comments included.
fn rename(manifest: &str, name: &str) -> Result<String, String> {
    let mut document: DocumentMut = manifest.parse().map_err(|e| format!("{e}"))?;
    let project: Option<&mut dyn TableLike> = document
        .get_mut("project")
        .and_then(Item::as_table_like_mut);
    let value = project
        .and_then(|project| {
            project.remove("title");
            project.get_mut("name")
        })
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
        let repository = "https://github.com/runeengine/a.template.git";
        for (source, dir, expected) in [
            ("runeengine/a.template", None, ""),
            ("runeengine/a.template.git", None, ""),
            ("runeengine/a.template", Some("games/2d"), "games/2d"),
            ("runeengine/a.template/2d", None, "2d"),
            ("runeengine/a.template/games/2d", None, "games/2d"),
        ] {
            assert_eq!(
                locate(source, dir).unwrap(),
                (repository.to_owned(), PathBuf::from(expected)),
                "{source}"
            );
        }
        assert!(locate("runeengine/a.template/2d", Some("3d")).is_err());
    }

    #[test]
    fn a_directory_is_in_the_repository() {
        for dir in ["..", "a/../..", "/a"] {
            assert!(locate("./foo", Some(dir)).is_err(), "{dir}");
        }
        for (path, inside) in [
            ("mods/a", true),
            ("./mods/../a", true),
            ("../a", false),
            ("mods/../../a", false),
            ("/a", false),
        ] {
            assert_eq!(stays_inside(Path::new(path)), inside, "{path}");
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
            let expected = (source.to_owned(), PathBuf::from("2d"));
            assert_eq!(locate(source, Some("2d")).unwrap(), expected);
        }
        for source in ["", "foo", "--foo"] {
            assert!(locate(source, None).is_err(), "{source}");
        }
    }

    #[test]
    fn only_the_name_changes() {
        let manifest = "# About\n[project]\nname = 'old' # its name\nversion = \"1.0.0\"\n\n\
                        [mods]\nname = \"1\"\n";
        assert_eq!(
            rename(manifest, "@alice/my_game").unwrap(),
            manifest.replace("'old'", "\"@alice/my_game\"")
        );
        assert_eq!(
            rename("project = { name = \"old\", version = \"1.0.0\" }\n", "new").unwrap(),
            "project = { name = \"new\", version = \"1.0.0\" }\n"
        );
        // The title is the template's.
        assert_eq!(
            rename(
                "[project]\nname = \"old\"\ntitle = \"Old\"\nversion = \"1.0.0\"\n",
                "new"
            )
            .unwrap(),
            "[project]\nname = \"new\"\nversion = \"1.0.0\"\n"
        );
    }
}
