//! `cargo xtask pre-push`: the names of the branches a push creates, against the rules of
//! `CONTRIBUTING.md`. Run by the `pre-push` hook in `.githooks`.
//!
//! A ruleset on GitHub refuses new branches too, but it only knows what comes before the `/`,
//! and does not say what is wrong (see `docs/design/releasing.md`).

use crate::commit_msg::{Report, TYPES};

/// Checks a push that git describes as `refs`: a line for each ref, `<local ref> <local hash>
/// <remote ref> <remote hash>`.
pub fn check(refs: &str) -> Report {
    let mut report = Report::default();
    for line in refs.lines() {
        let [_, local, remote_ref, remote] = line.split_whitespace().collect::<Vec<_>>()[..] else {
            continue;
        };
        // A hash of zeros is no commit: a branch to delete, or one the remote does not have.
        // Branches it has may be pushed to whatever their name, as the ruleset lets them.
        let none = |hash: &str| hash.bytes().all(|b| b == b'0');
        if none(local) || !none(remote) {
            continue;
        }
        let Some(branch) = remote_ref.strip_prefix("refs/heads/") else {
            continue;
        };
        if let Err(problem) = check_name(branch) {
            report.errors.push(format!(
                "branch `{branch}`: {problem}. Rename it with `git branch -m \
                 <type>/<short-description>`, such as `feat/registry-web-pages`"
            ));
        }
    }
    report
}

fn check_name(branch: &str) -> Result<(), String> {
    if ["main", "dist-index", "gh-pages"].contains(&branch)
        || branch.starts_with("release/")
        || branch.starts_with("dependabot/")
        || is_github_revert(branch)
    {
        return Ok(());
    }
    let Some((kind, description)) = branch.split_once('/') else {
        return Err("it does not start with a type and `/`".to_owned());
    };
    // `revert` is no type of commit, but has branches.
    if !TYPES.contains(&kind) && kind != "revert" {
        return Err(format!(
            "`{kind}` is not a type: use one of {}, revert",
            TYPES.join(", ")
        ));
    }
    if !is_kebab_case(description) {
        return Err(format!(
            "`{description}` is not in kebab-case: use lowercase letters and digits, with `-` \
             between words"
        ));
    }
    Ok(())
}

/// `revert-<number>-<branch>`, as GitHub's Revert button names a branch.
fn is_github_revert(branch: &str) -> bool {
    branch
        .strip_prefix("revert-")
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(number, reverted)| {
            !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) && !reverted.is_empty()
        })
}

/// Words joined by `-`. Versions keep their dots: `chore/release-0.0.2`.
fn is_kebab_case(text: &str) -> bool {
    text.split(['-', '.']).all(|word| {
        !word.is_empty()
            && word
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "d87d335a3fedcc263a9d31a7f2c4667d79aeb304";
    const NONE: &str = "0000000000000000000000000000000000000000";

    #[test]
    fn names() {
        for branch in [
            "main",
            "dist-index",
            "gh-pages",
            "release/v0.1",
            "feat/registry-web-pages",
            "fix/123-missing-entry",
            "chore/release-0.0.2",
            "revert/web-pages",
            "revert-12-feat/web-pages",
            "dependabot/github_actions/actions-1a2b",
        ] {
            assert_eq!(check_name(branch), Ok(()), "{branch}");
        }
        for (branch, expected) in [
            ("my-branch", "does not start with a type"),
            ("revert-web-pages", "does not start with a type"),
            ("feature/x", "`feature` is not a type"),
            ("Feat/x", "`Feat` is not a type"),
            ("feat/Web-Pages", "kebab-case"),
            ("feat/web_pages", "kebab-case"),
            ("feat/web--pages", "kebab-case"),
            ("feat/rmod/web-pages", "kebab-case"),
            ("feat/", "kebab-case"),
        ] {
            let problem = check_name(branch).unwrap_err();
            assert!(problem.contains(expected), "{branch}: {problem}");
        }
    }

    #[test]
    fn only_new_branches_are_checked() {
        let errors = |refs: &str| check(refs).errors.len();
        assert_eq!(errors(""), 0);
        assert_eq!(
            errors(&format!("refs/heads/x {HASH} refs/heads/x {NONE}\n")),
            1
        );
        // The name on the remote counts, not the local one.
        assert_eq!(
            errors(&format!("refs/heads/x {HASH} refs/heads/fix/x {NONE}\n")),
            0
        );
        // An existing branch, a deleted one, and a tag.
        assert_eq!(
            errors(&format!("refs/heads/x {HASH} refs/heads/x {HASH}\n")),
            0
        );
        assert_eq!(errors(&format!("(delete) {NONE} refs/heads/x {HASH}\n")), 0);
        assert_eq!(
            errors(&format!("refs/tags/x {HASH} refs/tags/x {NONE}\n")),
            0
        );
    }
}
