//! `cargo xtask pre-commit`: what is checked before a commit is made, by the `pre-commit` hook
//! in `.githooks`. Only what is quick: Clippy and the tests build Bevy, and are left to CI.

use crate::Result;
use crate::commit_msg::{Report, git};
use crate::language;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Checks the commit about to be made in the working tree at `root`.
pub fn pre_commit(root: &Path) -> Result<Report> {
    // Fails on a detached HEAD, as during a rebase.
    let branch = git(&["symbolic-ref", "--quiet", "--short", "HEAD"]).ok();
    // Deleted files have nothing to check.
    let staged = git(&[
        "diff",
        "--cached",
        "--name-only",
        "--no-renames",
        "--diff-filter=d",
        "-z",
    ])?;
    let rust: Vec<&str> = staged
        .split_terminator('\0')
        .filter(|path| path.ends_with(".rs"))
        .collect();
    let unformatted = if rust.is_empty() {
        Vec::new()
    } else {
        unformatted(root)?
    };
    let mut report = check(root, branch.as_deref().map(str::trim), &rust, &unformatted);
    let foreign = language::check(root, staged.split_terminator('\0'))?;
    report.errors.extend(foreign.errors);
    Ok(report)
}

/// `staged` are the Rust files, relative to `root`, as git has them.
fn check(root: &Path, branch: Option<&str>, staged: &[&str], unformatted: &[PathBuf]) -> Report {
    let mut report = Report::default();
    if branch == Some("main") {
        // GitHub would refuse the push: changes only reach main by pull request.
        report.errors.push(
            "commits are not made on main: `git switch -c <type>/<short-description>` moves to a \
             branch, with what is staged"
                .to_owned(),
        );
    }
    // Compared as the file system has them: rustfmt may write a path in another way.
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let unformatted: Vec<PathBuf> = unformatted.iter().map(|path| real(path)).collect();
    for path in staged {
        if unformatted.contains(&real(&root.join(path))) {
            report.errors.push(format!(
                "{path} is not formatted: run `cargo fmt --all`, and stage it again"
            ));
        }
    }
    report
}

/// The files of the workspace at `root` that `cargo fmt` would change. It reads the working
/// tree, so a file staged in part is judged by all of it.
fn unformatted(root: &Path) -> Result<Vec<PathBuf>> {
    let output = Command::new("cargo")
        .args(["fmt", "--all", "--", "--check", "--files-with-diff"])
        .current_dir(root)
        .output()?;
    let files: Vec<PathBuf> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(PathBuf::from)
        .collect();
    // It also fails when it finds such files, but then it names them.
    if !output.status.success() && files.is_empty() {
        return Err(format!(
            "cargo fmt failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commits_on_main_are_refused() {
        let root = Path::new("");
        let report = check(root, Some("main"), &[], &[]);
        assert_eq!((report.warnings.len(), report.errors.len()), (0, 1));
        for branch in [Some("feat/main"), None] {
            assert_eq!(check(root, branch, &[], &[]), Report::default());
        }
    }

    #[test]
    fn only_staged_files_have_to_be_formatted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/a.rs"), "").unwrap();
        let staged = ["src/a.rs"];
        let other = dir.path().join("src/b.rs");
        // The same file, written in another way.
        let same = dir.path().join("src").join("..").join("src").join("a.rs");
        assert_eq!(
            check(dir.path(), None, &staged, &[other]),
            Report::default()
        );
        assert_eq!(check(dir.path(), None, &staged, &[same]).errors.len(), 1);
    }
}
