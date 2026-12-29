//! `cargo xtask commit-msg`: a commit message against the rules of `CONTRIBUTING.md`. Run by
//! the `commit-msg` hook in `.githooks`. `cargo xtask pr-message` checks the title and
//! description of a pull request the same way, since they become the message of its commit.
//!
//! What is sure to break a rule is an error; what only looks like it is a warning, which lets
//! the commit through. Whether a change to code is a `feat`, `fix`, `perf` or `refactor`
//! cannot be told from the files, so choosing between those is left to the author.

use crate::Result;
use std::path::Path;
use std::process::Command;

pub(crate) const TYPES: [&str; 9] = [
    "feat", "fix", "perf", "refactor", "test", "docs", "build", "ci", "chore",
];

/// Length from which a subject is warned about: the rule says "about 72".
const SUBJECT_WIDTH: usize = 72;

/// What git puts above the diff `git commit --verbose` shows in the message file.
const SCISSORS: &str = "------------------------ >8 ------------------------";

/// What [`check`] found, in the order of the message.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

/// What a changed file is, as far as the type of a commit goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Docs,
    Test,
    Ci,
    Xtask,
    /// Manifests, lockfiles, and the settings of Cargo and the toolchain.
    Manifest,
    Code,
    /// Says nothing about the type: examples, and files such as `.gitignore`.
    Other,
}

/// A file the commit changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    pub kind: Kind,
    /// Only comments and blank lines change.
    pub comments_only: bool,
}

/// Checks `message`, as git leaves it in the message file, for a commit making `changes` in
/// a workspace with the directories `crates` under `crates/`.
pub fn check(message: &str, crates: &[String], changes: &[Change]) -> Report {
    let lines: Vec<&str> = message
        .lines()
        .take_while(|line| !(line.starts_with('#') && line.ends_with(SCISSORS)))
        .filter(|line| !line.starts_with('#'))
        .map(str::trim_end)
        .skip_while(|line| line.is_empty())
        .collect();
    // Git itself refuses an empty message.
    let Some((&subject, body)) = lines.split_first() else {
        return Report::default();
    };
    // Written by git: merges, reverts, and commits to be squashed by a rebase.
    if is_revert(subject)
        || ["Merge ", "fixup! ", "squash! ", "amend! "]
            .iter()
            .any(|prefix| subject.starts_with(prefix))
    {
        return Report::default();
    }
    check_parts(subject, body, crates, changes)
}

/// Checks the `title` and `description` of a pull request making `changes`, as [`check`] does
/// the message of a commit.
pub fn check_pull_request(
    title: &str,
    description: &str,
    crates: &[String],
    changes: &[Change],
) -> Report {
    if is_revert(title) {
        return Report::default();
    }
    let body: Vec<&str> = description.lines().map(str::trim_end).collect();
    check_parts(title, &body, crates, changes)
}

/// Whether git or GitHub wrote `subject`, for a commit that reverts another, or that reverts a
/// revert.
fn is_revert(subject: &str) -> bool {
    subject.starts_with("Revert \"") || subject.starts_with("Reapply \"")
}

fn check_parts(subject: &str, body: &[&str], crates: &[String], changes: &[Change]) -> Report {
    let mut report = Report::default();
    let Some((head, description)) = subject.split_once(':') else {
        report.errors.push(format!(
            "the subject is not `<type>(<crate>): <Description>`: `{subject}`"
        ));
        return report;
    };
    let (head, breaking) = match head.strip_suffix('!') {
        Some(head) => (head, true),
        None => (head, false),
    };
    let (kind, scope) = match head.split_once('(') {
        Some((kind, scope)) => match scope.strip_suffix(')') {
            Some(scope) => (kind, Some(scope)),
            None => {
                report
                    .errors
                    .push(format!("the scope is not closed: `{head}`"));
                (kind, None)
            }
        },
        None => (head, None),
    };

    if TYPES.contains(&kind) {
        check_type(kind, changes, &mut report);
    } else {
        report.errors.push(format!(
            "`{kind}` is not a type: use one of {}",
            TYPES.join(", ")
        ));
    }
    if let Some(scope) = scope {
        check_scope(kind, scope, crates, &mut report);
    }
    check_description(description, &mut report);
    let width = subject.chars().count();
    if width > SUBJECT_WIDTH {
        report.warnings.push(format!(
            "the subject has {width} characters: keep it within about {SUBJECT_WIDTH}"
        ));
    }
    check_breaking(breaking, body, &mut report);
    report
}

fn check_scope(kind: &str, scope: &str, crates: &[String], report: &mut Report) {
    let names: Vec<&str> = scope.split(", ").collect();
    if names.len() > 2 {
        report.errors.push(
            "more than two crates in the scope: name the one or two the commit is about, or none"
                .to_owned(),
        );
    }
    for name in names {
        if name == "deps" {
            if !["build", "ci"].contains(&kind) {
                report.errors.push(format!(
                    "`deps` is the scope of raised dependencies, `build(deps)`, not of `{kind}`"
                ));
            }
        } else if !crates.iter().any(|known| known == name) {
            report.errors.push(format!(
                "`{name}` is not a directory under crates/, nor `deps` (two are written `a, b`)"
            ));
        }
    }
}

fn check_description(description: &str, report: &mut Report) {
    let text = description.trim_start();
    if text.is_empty() {
        report
            .errors
            .push("nothing describes the change after the colon".to_owned());
        return;
    }
    if description.len() - text.len() != 1 || !description.starts_with(' ') {
        report
            .errors
            .push("put exactly one space after the colon".to_owned());
    }
    if text.starts_with(char::is_lowercase) {
        report
            .errors
            .push("start with a capital after the colon".to_owned());
    }
    if text.ends_with('.') {
        report
            .errors
            .push("leave out the period at the end of the subject".to_owned());
    }
    let first = text.split_whitespace().next().unwrap_or_default();
    if not_imperative(first) {
        report.errors.push(format!(
            "`{first}` is not in the imperative: write `Add`, not `Added`, `Adds` or `Adding`"
        ));
    }
}

/// Whether `word` looks like a verb in another form than the imperative. Goes by its ending,
/// with the verbs that end so in the imperative listed.
fn not_imperative(word: &str) -> bool {
    // Names in code, such as `rune_alias` or `HashSets`, are not verbs.
    if !word.chars().all(|c| c.is_ascii_alphabetic())
        || word.chars().skip(1).any(|c| c.is_ascii_uppercase())
    {
        return false;
    }
    let word = word.to_ascii_lowercase();
    const PAST: [&str; 11] = [
        "built", "chose", "did", "gave", "kept", "made", "ran", "took", "went", "wrote", "was",
    ];
    const IMPERATIVE: [&str; 17] = [
        "alias", "bias", "bring", "embed", "exceed", "feed", "focus", "need", "ping", "proceed",
        "ring", "seed", "shed", "speed", "spring", "string", "succeed",
    ];
    if IMPERATIVE.contains(&word.as_str()) {
        return false;
    }
    PAST.contains(&word.as_str())
        || word.ends_with("ed")
        || word.ends_with("ing")
        || (word.ends_with('s') && !word.ends_with("ss"))
}

fn check_breaking(marked: bool, body: &[&str], report: &mut Report) {
    const FOOTER: &str = "BREAKING CHANGE:";
    let mut footer = false;
    for line in body {
        if let Some(text) = line.strip_prefix(FOOTER) {
            footer = true;
            if text.trim().is_empty() {
                report.errors.push(format!(
                    "say what breaks, and what to do about it, on the line of `{FOOTER}`"
                ));
            }
        } else if line
            .replace('-', " ")
            .to_ascii_uppercase()
            .starts_with(FOOTER)
        {
            footer = true;
            report
                .errors
                .push(format!("write the footer as `{FOOTER}`: `{line}`"));
        }
    }
    if marked && !footer {
        report.errors.push(format!(
            "`!` marks a breaking change: add a `{FOOTER}` footer saying what breaks and what to \
             do about it"
        ));
    }
    if footer && !marked {
        report.errors.push(format!(
            "the message has a `{FOOTER}` footer: mark the subject with `!` before the colon"
        ));
    }
}

/// Checks the type against the files changed, as far as they can tell.
fn check_type(kind: &str, changes: &[Change], report: &mut Report) {
    // `git commit --allow-empty`.
    if changes.is_empty() {
        return;
    }
    let any = |kinds: &[Kind]| changes.iter().any(|change| kinds.contains(&change.kind));
    let outside = |kinds: &[Kind]| {
        changes
            .iter()
            .find(|change| !kinds.contains(&change.kind) && !change.comments_only)
            .map(|change| change.path.as_str())
    };
    // Only comments change in what is not documentation itself: `docs` fits, and so may the
    // type of the files.
    let comments =
        outside(&[Kind::Docs]).is_none() && !changes.iter().all(|c| c.kind == Kind::Docs);

    match kind {
        "docs" => {
            if let Some(path) = outside(&[Kind::Docs]) {
                report.errors.push(format!(
                    "`docs` is for documentation only, but {path} changes too"
                ));
            }
        }
        "test" => {
            // Tests may need dev-dependencies and examples.
            if let Some(path) = outside(&[Kind::Test, Kind::Docs, Kind::Manifest, Kind::Other]) {
                report
                    .errors
                    .push(format!("`test` is for tests only, but {path} changes too"));
            } else if !any(&[Kind::Test, Kind::Other]) {
                report
                    .errors
                    .push("`test` is for tests, but none changes".to_owned());
            }
        }
        "ci" => {
            if !any(&[Kind::Ci]) {
                report
                    .errors
                    .push("`ci` is for workflows, but nothing under .github/ changes".to_owned());
            }
        }
        "build" => {
            if !any(&[Kind::Manifest, Kind::Xtask, Kind::Other]) {
                report.errors.push(
                    "`build` is for manifests, dependencies, packaging and xtask, but none changes"
                        .to_owned(),
                );
            }
        }
        // feat, fix, perf, refactor and chore. Documentation and tests come along with any of
        // them, so the other files decide.
        _ if comments => {}
        _ => {
            if any(&[Kind::Code]) {
                if kind == "chore" {
                    report.warnings.push(
                        "`chore` is for what no other type fits, but code changes: is it a \
                         `refactor`?"
                            .to_owned(),
                    );
                }
            } else if any(&[Kind::Other]) {
                // Nothing to tell from.
            } else if any(&[Kind::Ci]) && !any(&[Kind::Manifest, Kind::Xtask]) {
                report
                    .errors
                    .push(format!("only .github/ changes: use `ci`, not `{kind}`"));
            } else if any(&[Kind::Xtask]) && !any(&[Kind::Ci]) {
                report
                    .errors
                    .push(format!("only xtask changes: use `build`, not `{kind}`"));
            } else if any(&[Kind::Manifest, Kind::Xtask]) {
                // Manifests can change what a crate does, by its default features for one.
                report.warnings.push(format!(
                    "no code changes, only manifests, xtask or workflows: is it `build` or `ci` \
                     rather than `{kind}`?"
                ));
            } else if any(&[Kind::Test]) {
                report
                    .errors
                    .push(format!("only tests change: use `test`, not `{kind}`"));
            } else {
                report.errors.push(format!(
                    "only documentation changes: use `docs`, not `{kind}`"
                ));
            }
        }
    }
}

/// What the file at `path` is, by its path alone.
fn kind_of(path: &str) -> Kind {
    let parts: Vec<&str> = path.split('/').collect();
    let name = parts[parts.len() - 1];
    let in_crate = |directory| parts[0] == "crates" && parts.get(2) == Some(&directory);
    if parts[0] == ".github" {
        Kind::Ci
    } else if in_crate("tests") {
        Kind::Test
    } else if in_crate("examples") {
        Kind::Other
    } else if parts[0] == "docs" || name.ends_with(".md") || name.starts_with("LICENSE") {
        Kind::Docs
    } else if parts[0] == "examples" {
        Kind::Other
    } else if path.starts_with("crates/xtask/") {
        Kind::Xtask
    } else if parts[0] == ".cargo"
        || [
            "Cargo.toml",
            "Cargo.lock",
            "build.rs",
            "deny.toml",
            "rust-toolchain.toml",
        ]
        .contains(&name)
    {
        Kind::Manifest
    } else if parts[0] == "crates" {
        Kind::Code
    } else {
        Kind::Other
    }
}

/// One file of a diff.
struct FileDiff {
    path: String,
    /// Lines removed and added, without their `-` or `+`.
    lines: Vec<String>,
    /// First and last line of each hunk in the new file, counted from 1.
    hunks: Vec<(usize, usize)>,
    /// Has content to look at: not binary, nor only a change of mode.
    text: bool,
}

/// Reads the output of the `git diff` in [`changes`].
fn parse_diff(diff: &str) -> Vec<FileDiff> {
    let mut files: Vec<FileDiff> = Vec::new();
    let mut in_hunk = false;
    for line in diff.lines() {
        // No line of a hunk starts so: they all start with `+`, `-` or `\`.
        if let Some(paths) = line.strip_prefix("diff --git ") {
            // `a/<path> b/<path>`, the same path twice since renames are not looked for.
            let length = paths.len().saturating_sub("a/ b/".len()) / 2;
            files.push(FileDiff {
                path: paths.get(2..2 + length).unwrap_or(paths).to_owned(),
                lines: Vec::new(),
                hunks: Vec::new(),
                text: false,
            });
            in_hunk = false;
        } else if let Some(file) = files.last_mut() {
            if let Some(hunk) = line.strip_prefix("@@ ") {
                in_hunk = true;
                file.text = true;
                // `-<start>,<count> +<start>,<count> @@`, a count of 1 being left out.
                let range = hunk
                    .split_whitespace()
                    .find_map(|part| part.strip_prefix('+'))
                    .unwrap_or_default();
                let (start, count) = range.split_once(',').unwrap_or((range, "1"));
                let start: usize = start.parse().unwrap_or(0);
                let count: usize = count.parse().unwrap_or(0);
                file.hunks.push((start, start + count.saturating_sub(1)));
            } else if in_hunk && let Some(content) = line.strip_prefix(['+', '-']) {
                file.lines.push(content.to_owned());
            }
        }
    }
    files
}

impl FileDiff {
    fn comments_only(&self) -> bool {
        let markers: &[&str] = match self.path.rsplit('.').next() {
            Some("rs") => &["//"],
            Some("toml" | "yml" | "yaml" | "sh") => &["#"],
            _ => return false,
        };
        self.text
            && self.lines.iter().all(|line| {
                let line = line.trim_start();
                // A shebang is not a comment.
                line.is_empty()
                    || (!line.starts_with("#!") && markers.iter().any(|m| line.starts_with(m)))
            })
    }

    /// Whether every hunk is in the test module of `source`, the file as committed.
    fn in_test_module(&self, source: &str) -> bool {
        let lines: Vec<&str> = source.lines().collect();
        let Some(module) = lines.windows(2).position(|pair| {
            pair[0] == "#[cfg(test)]" && pair[1].starts_with("mod ") && pair[1].ends_with('{')
        }) else {
            return false;
        };
        let Some(length) = lines[module..].iter().position(|&line| line == "}") else {
            return false;
        };
        // Counted from 1, and with the blank line above, which is added with the module.
        let first = if module > 0 && lines[module - 1].is_empty() {
            module
        } else {
            module + 1
        };
        let last = module + length + 1;
        self.text
            && self
                .hunks
                .iter()
                .all(|&(start, end)| start >= first && end <= last)
    }
}

/// The files the commit being made changes, from the index.
pub fn staged_changes() -> Result<Vec<Change>> {
    changes(&["--cached", &base()?], "")
}

/// The files that change from the commit `base` to `HEAD`.
pub fn changes_since(base: &str) -> Result<Vec<Change>> {
    changes(&[base, "HEAD"], "HEAD")
}

/// The files `git diff <compared>` tells of. `new` is where their new content is, as in
/// `git show <new>:<path>`: a commit, or nothing for the index.
fn changes(compared: &[&str], new: &str) -> Result<Vec<Change>> {
    let mut args = vec![
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-renames",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--src-prefix=a/",
        "--dst-prefix=b/",
        "--unified=0",
        "--inter-hunk-context=0",
    ];
    args.extend(compared);
    args.push("--");
    parse_diff(&git(&args)?)
        .into_iter()
        .map(|file| {
            let mut kind = kind_of(&file.path);
            let comments_only = file.comments_only();
            if matches!(kind, Kind::Code | Kind::Xtask)
                && !comments_only
                && file.path.ends_with(".rs")
                // A deleted file has no new source, and is not a change to its tests.
                && let Ok(source) = git(&["show", &format!("{new}:{}", file.path)])
                && file.in_test_module(&source)
            {
                kind = Kind::Test;
            }
            Ok(Change {
                path: file.path,
                kind,
                comments_only,
            })
        })
        .collect()
}

/// The commit the one being made is compared with: `HEAD`, or its parent when amending.
fn base() -> Result<String> {
    let parent_of = |commit: &str| -> Result<String> {
        match git(&["rev-parse", "--verify", "--quiet", commit]) {
            Ok(hash) => Ok(hash.trim().to_owned()),
            // The first commit: compared with the empty tree.
            Err(_) => Ok(git(&["hash-object", "-t", "tree", "--stdin"])?
                .trim()
                .to_owned()),
        }
    };
    // Git does not tell the hook that it is amending, but an amended commit keeps its author
    // date, which git passes on as `@<seconds> <zone>`.
    let amending = std::env::var("GIT_AUTHOR_DATE").is_ok_and(|date| {
        git(&["log", "-1", "--format=%ad", "--date=raw"])
            .is_ok_and(|head| head.trim() == date.trim_start_matches('@'))
    });
    parent_of(if amending { "HEAD^" } else { "HEAD" })
}

/// The directories under `crates/` in the workspace at `root` that hold a crate.
pub fn crate_names(root: &Path) -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(root.join("crates"))? {
        let entry = entry?;
        if entry.path().join("Cargo.toml").is_file() {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(names)
}

/// The root of the working tree the commit is made in.
pub fn root() -> Result<String> {
    Ok(git(&["rev-parse", "--show-toplevel"])?.trim().to_owned())
}

pub(crate) fn git(args: &[&str]) -> Result<String> {
    // Without input, `hash-object --stdin` hashes nothing: the empty tree.
    let output = Command::new("git")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str) -> Change {
        Change {
            path: path.to_owned(),
            kind: kind_of(path),
            comments_only: false,
        }
    }

    fn report(message: &str, paths: &[&str]) -> Report {
        let crates = ["rmod", "rmod_api", "rmod_client", "xtask"].map(str::to_owned);
        let changes: Vec<Change> = paths.iter().map(|path| change(path)).collect();
        check(message, &crates, &changes)
    }

    #[test]
    fn examples_say_nothing_about_the_type() {
        let mod_dir = "examples/mods/minimal_mod";
        for file in ["Cargo.toml", "src/lib.rs", "rmod.toml"] {
            assert_eq!(kind_of(&format!("{mod_dir}/{file}")), Kind::Other, "{file}");
        }
        assert_eq!(kind_of("examples/README.md"), Kind::Docs);
    }

    #[track_caller]
    fn passes(message: &str, paths: &[&str]) {
        assert_eq!(report(message, paths), Report::default(), "{message}");
    }

    #[track_caller]
    fn fails(message: &str, paths: &[&str], expected: &str) {
        let report = report(message, paths);
        assert!(
            report.errors.len() == 1 && report.errors[0].contains(expected),
            "{message}: {report:?}"
        );
    }

    #[track_caller]
    fn warns(message: &str, paths: &[&str], expected: &str) {
        let report = report(message, paths);
        assert!(
            report.errors.is_empty()
                && report.warnings.len() == 1
                && report.warnings[0].contains(expected),
            "{message}: {report:?}"
        );
    }

    const CODE: &[&str] = &["crates/rmod/src/lib.rs"];

    #[test]
    fn subjects() {
        passes("feat(rmod): Add archives", CODE);
        passes("feat(rmod_api, rmod_client): Add paging", CODE);
        passes("fix: Fail early\n\nWhy.\n# a comment", CODE);
        passes("Merge branch 'x'", CODE);
        passes("Revert \"feat: Add x\"", CODE);
        passes("Reapply \"feat: Add x\"", CODE);
        fails("Revert the paging", CODE, "is not `<type>");
        passes("fixup! anything", CODE);
        fails("first commit", CODE, "is not `<type>");
        fails("feature: Add x", CODE, "is not a type");
        fails("feat:Add x", CODE, "one space");
        fails("feat:  Add x", CODE, "one space");
        fails("feat: add x", CODE, "capital");
        fails("feat: Add x.", CODE, "period");
        fails("feat:", CODE, "nothing describes");
        fails("feat(rmod: Add x", CODE, "not closed");
        warns(
            &format!("feat: Add {}", "x".repeat(70)),
            CODE,
            "80 characters",
        );
    }

    #[test]
    fn verbose_diff_is_not_read() {
        passes(
            &format!("feat: Add x\n# {SCISSORS}\n# Do not modify.\nBREAKING CHANGE: no"),
            CODE,
        );
    }

    #[test]
    fn pull_requests() {
        let check = |title, description| {
            check_pull_request(title, description, &["rmod".to_owned()], &[change(CODE[0])])
        };
        for (title, description) in [
            ("feat(rmod): Add x", ""),
            (
                "feat(rmod)!: Drop x",
                "# Why\r\n\r\nBREAKING CHANGE: Use y.\r\n",
            ),
            ("Revert \"feat: Add x\"", "Reverts #1"),
            ("Reapply \"feat: Add x\"", "Reverts #2"),
        ] {
            assert_eq!(check(title, description), Report::default(), "{title}");
        }
        // Not left out as a comment, nor as a commit a rebase would squash.
        for title in [
            "# Title",
            "fixup! feat: Add x",
            "Merge x",
            "feat!: Drop x",
            "",
        ] {
            assert_eq!(check(title, "feat: Add x").errors.len(), 1, "{title}");
        }
    }

    #[test]
    fn scopes() {
        passes("build(deps): Raise bevy", &["Cargo.lock"]);
        passes("ci(deps): Raise actions", &[".github/workflows/ci.yml"]);
        fails("feat(deps): Add x", CODE, "raised dependencies");
        fails("feat(rmods): Add x", CODE, "`rmods` is not a directory");
        fails("feat(rmod,rmod_api): Add x", CODE, "not a directory");
        fails("feat(): Add x", CODE, "not a directory");
        fails("feat(rmod, rmod_api, xtask): Add x", CODE, "more than two");
    }

    #[test]
    fn imperative() {
        for word in ["Added", "Adds", "Adding", "Fixes", "Made", "Uses"] {
            fails(&format!("feat: {word} x"), CODE, "imperative");
        }
        for word in [
            "Add", "Pass", "Embed", "Process", "Bring", "HashSets", "`Adds`",
        ] {
            passes(&format!("feat: {word} x"), CODE);
        }
    }

    #[test]
    fn breaking_changes() {
        passes("feat!: Drop x\n\nBREAKING CHANGE: Use y.", CODE);
        fails("feat!: Drop x", CODE, "add a `BREAKING CHANGE:`");
        fails("feat: Drop x\n\nBREAKING CHANGE: Use y.", CODE, "with `!`");
        fails("feat!: Drop x\n\nBREAKING CHANGE:", CODE, "say what breaks");
        fails(
            "feat!: Drop x\n\nBreaking-change: Use y.",
            CODE,
            "write the footer",
        );
    }

    #[test]
    fn types() {
        let docs = "docs/design/toolchains.md";
        let test = "crates/rmod/tests/a.rs";
        let ci = ".github/workflows/ci.yml";
        let xtask = "crates/xtask/src/lib.rs";
        passes("feat: Add x", &[CODE[0], docs, test, ci, "Cargo.toml"]);
        passes("docs: Describe x", &[docs, "crates/rmod/README.md"]);
        passes(
            "test: Cover x",
            &[test, "crates/rmod/Cargo.toml", "Cargo.lock"],
        );
        passes("ci: Test x", &[ci, docs]);
        passes("build(xtask): Check x", &[xtask, ".githooks/commit-msg"]);
        passes("chore: Ignore x", &[".gitignore"]);
        passes("feat: Allow x", &[]);
        fails(
            "docs: Describe x",
            &[docs, CODE[0]],
            "documentation only, but crates/rmod/src",
        );
        fails(
            "test: Cover x",
            &[test, CODE[0]],
            "tests only, but crates/rmod/src",
        );
        fails("test: Cover x", &[docs], "none changes");
        fails("ci: Test x", CODE, "nothing under .github/");
        fails("build: Raise x", CODE, "none changes");
        fails("feat: Describe x", &[docs], "use `docs`");
        fails("fix: Cover x", &[test, docs], "use `test`");
        fails("fix: Test x", &[ci], "use `ci`");
        fails("feat(xtask): Check x", &[xtask], "use `build`");
        warns(
            "feat: Turn on x",
            &["crates/rmod/Cargo.toml"],
            "is it `build`",
        );
        warns("chore: Tidy x", CODE, "is it a `refactor`");
    }

    #[test]
    fn comments_are_documentation() {
        let changes = [Change {
            comments_only: true,
            ..change(CODE[0])
        }];
        for message in ["docs(rmod): Describe x", "refactor: Reword x"] {
            assert_eq!(
                check(message, &["rmod".to_owned()], &changes),
                Report::default()
            );
        }
    }

    #[test]
    fn diffs() {
        let files = parse_diff(
            "diff --git a/crates/a b/x.rs b/crates/a b/x.rs\nindex 1..2 100644\n\
             --- a/crates/a b/x.rs\n+++ b/crates/a b/x.rs\n\
             @@ -3,0 +4,2 @@ fn x() {\n+/// Doc\n+\n@@ -9 +11 @@\n--- old\n+// new\n\
             diff --git a/y.png b/y.png\nBinary files a/y.png and b/y.png differ\n",
        );
        assert_eq!(files[0].path, "crates/a b/x.rs");
        assert_eq!(files[0].lines, ["/// Doc", "", "-- old", "// new"]);
        assert_eq!(files[0].hunks, [(4, 5), (11, 11)]);
        assert!(!files[0].comments_only());
        assert_eq!(files[1].path, "y.png");
        assert!(!files[1].comments_only());

        let docs = parse_diff("diff --git a/x.rs b/x.rs\n@@ -1 +1 @@\n-    // a\n+    //! b\n");
        assert!(docs[0].comments_only());
    }

    #[test]
    fn test_modules() {
        let source = "fn a() {}\n\n#[cfg(test)]\nmod tests {\n    // ...\n}\nfn b() {}\n";
        let file = |hunks: &[(usize, usize)]| FileDiff {
            path: "x.rs".to_owned(),
            lines: Vec::new(),
            hunks: hunks.to_vec(),
            text: true,
        };
        assert!(file(&[(5, 5)]).in_test_module(source));
        assert!(file(&[(2, 6)]).in_test_module(source));
        assert!(!file(&[(1, 1), (5, 5)]).in_test_module(source));
        assert!(!file(&[(7, 7)]).in_test_module(source));
        assert!(!file(&[(5, 7)]).in_test_module(source));
        assert!(!file(&[(5, 5)]).in_test_module("fn a() {}\n"));
    }
}
