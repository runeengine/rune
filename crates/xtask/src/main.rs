use clap::{Parser, Subcommand};
use rune_toolchain::TARGET;
use semver::Version;
use std::path::PathBuf;
use std::process::ExitCode;
use xtask::commit_msg::Report;
use xtask::index::{self, KEY_PASSWORD_ENV, SigningKey};
use xtask::{
    build_mod, commit_msg, html_engine, language, package, pre_commit, pre_push, setup, tsc,
    versions,
};

/// Release tasks: packaging runtimes and publishing their signed index. Also checks commits
/// and their messages.
#[derive(Parser)]
#[command(name = "cargo xtask")]
struct Cli {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Prepare a fresh clone: turn on the Git hooks, add the Rust components and target CI
    /// uses, build the mods in examples, and install tsc
    Setup,
    /// Build mods written in Rust into their mod directories: by default, all those in
    /// examples
    BuildMod {
        /// Mod directories, with the rmod.toml and the crate of each
        dirs: Vec<PathBuf>,
    },
    /// Build the engine that shows web exports of other engines, for RUNE_HTML_ENGINE. Downloads
    /// CEF, which takes hundreds of MB, unless it is in CEF_PATH
    HtmlEngine {
        /// Directory to put it in: a new one, or one with an engine to replace
        out: PathBuf,
        #[arg(long)]
        release: bool,
    },
    /// Install tsc 7, the compiler of TypeScript, in .tools of the clone, unless PATH has it
    InstallTsc,
    /// Pack a built rune-rt into a toolchain archive, with its index entry (<archive>.json)
    PackageRuntime {
        /// The rune-rt executable, as built for --target
        #[arg(long)]
        exe: PathBuf,
        /// Target it was built for
        #[arg(long, default_value = TARGET)]
        target: String,
        /// Version it is published as: runeengine_runtime's, which xtask cannot know, since
        /// each release has a version of its own
        #[arg(long)]
        version: Version,
        /// Directory to write the archive and its entry to
        #[arg(long)]
        out: PathBuf,
        /// Also run the executable and check that it describes itself as packaged (only
        /// where it can run)
        #[arg(long)]
        check: bool,
    },
    /// Make a signing key: index.key (secret) and index.pub. Encrypted with
    /// RUNE_DIST_KEY_PASSWORD if set
    Keygen {
        /// Directory to write the keys to
        #[arg(long)]
        out: PathBuf,
        /// Allow a key without a password, for tests and local mirrors
        #[arg(long)]
        unencrypted: bool,
    },
    /// Check that a signing key can be read and is one of the official ones built into fronts;
    /// run by the check-key.yml workflow. Signs nothing
    CheckKey {
        /// The secret signing key, opened with RUNE_DIST_KEY_PASSWORD if set
        #[arg(long)]
        key: PathBuf,
    },
    /// Add the version packaged in --fragments to the index, and sign it; also sign each
    /// archive (<archive>.minisig, next to it), for installing without the index
    PublishIndex {
        /// Directory holding the archives and entries written by package-runtime
        #[arg(long)]
        fragments: PathBuf,
        /// Directory holding the published index (<dir>/runtime/index.json and .sig), such as
        /// a checkout of the dist-index branch or a mirror
        #[arg(long, required_unless_present = "new")]
        current: Option<PathBuf>,
        /// Start a new index, for the first release
        #[arg(long, conflicts_with = "current", requires = "out")]
        new: bool,
        /// The secret signing key
        #[arg(long)]
        key: PathBuf,
        /// Refuse a key that is not one of the official ones built into fronts
        #[arg(long)]
        official: bool,
        /// Directory to write runtime/index.json and runtime/index.json.sig to; --current by
        /// default
        #[arg(long)]
        out: Option<PathBuf>,
        /// Also copy the archives and their signatures to <out>/runtime/<version>/, as a
        /// mirror serves them
        #[arg(long)]
        with_archives: bool,
    },
    /// Mark a published version yanked (or no longer, with --undo), and sign the index
    Yank {
        #[arg(long)]
        version: Version,
        #[arg(long)]
        undo: bool,
        /// Directory holding the published index, as for publish-index
        #[arg(long)]
        current: PathBuf,
        #[arg(long)]
        key: PathBuf,
        /// Refuse a key that is not an official one, as for publish-index
        #[arg(long)]
        official: bool,
        /// --current by default
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Check that the commit is not made on main, that staged Rust files are formatted and that
    /// staged files are in English; run by the pre-commit hook
    PreCommit,
    /// Check a commit message, and its type against the staged files, by the rules of
    /// CONTRIBUTING.md; run by the commit-msg hook
    CommitMsg {
        /// The file git wrote the message to
        file: PathBuf,
    },
    /// Check the names of the branches a push creates, by the rules of CONTRIBUTING.md; run by
    /// the pre-push hook, with what git tells it on standard input
    PrePush,
    /// Check that comments and documentation are in English, in every file git tracks; run by
    /// the ci.yml workflow
    Language,
    /// Check that every crate names its release, and that the crates of a release have the same
    /// version; run by the ci.yml workflow
    CheckVersions,
    /// Check the title and description of a pull request like a commit message, read from
    /// PR_TITLE and PR_BODY; run by the pull-request.yml workflow
    PrMessage {
        /// Commit the changes up to HEAD are counted from
        #[arg(long)]
        base: String,
    },
    /// Build, test and measure what runs Rune in browsers: `cargo xtask-web`
    #[cfg(feature = "web")]
    Web {
        #[command(subcommand)]
        task: xtask::web::Task,
    },
}

fn main() -> ExitCode {
    match run(Cli::parse().task) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(task: Task) -> xtask::Result<()> {
    match task {
        Task::Setup => setup::setup(commit_msg::root()?.as_ref())?,
        Task::BuildMod { dirs } => build_mod::build_mods(build_mod::repository(), &dirs)?,
        #[cfg(feature = "web")]
        Task::Web { task } => xtask::web::run(task)?,
        Task::HtmlEngine { out, release } => html_engine::build(&out, release)?,
        Task::InstallTsc => tsc::install(commit_msg::root()?.as_ref())?,
        Task::PackageRuntime {
            exe,
            target,
            version,
            out,
            check,
        } => {
            if check {
                package::check_runtime(&exe, &version, &target)?;
            }
            let packaged = package::package_runtime(&version, &target, &exe, &out)?;
            let archive = &packaged.fragment.archive;
            println!(
                "packaged {} ({} bytes, sha256 {})",
                packaged.archive_path.display(),
                archive.size,
                archive.sha256
            );
        }
        Task::Keygen { out, unencrypted } => {
            let password = std::env::var(KEY_PASSWORD_ENV).ok();
            if password.is_none() && !unencrypted {
                return Err(format!(
                    "set {KEY_PASSWORD_ENV} to encrypt the key, or pass --unencrypted"
                )
                .into());
            }
            let key = index::keygen(&out, password)?;
            println!("secret key: {}", key.secret_path.display());
            println!("public key: {}", key.public_base64);
        }
        Task::CheckKey { key } => {
            let key = SigningKey::load(&key)?;
            key.require_official()?;
            println!("{} is an official key", key.public_base64());
        }
        Task::PublishIndex {
            fragments,
            current,
            new,
            key,
            official,
            out,
            with_archives,
        } => {
            let key = SigningKey::load(&key)?;
            if official {
                key.require_official()?;
            }
            let (mut index, out) = match (current, new, out) {
                (_, true, Some(out)) => (index::empty_index(), out),
                (Some(current), false, out) => (
                    index::current_index(&current, &key)?,
                    out.unwrap_or(current),
                ),
                _ => unreachable!("clap requires --current, or --new with --out"),
            };
            let packaged = index::read_fragments(&fragments)?;
            let entries: Vec<_> = packaged
                .iter()
                .map(|(fragment, _)| fragment.clone())
                .collect();
            let version = index::add_version(&mut index, &entries)?;
            for signature in index::sign_archives(&packaged, &key)? {
                println!("signed {}", signature.display());
            }
            if with_archives {
                index::copy_archives(&packaged, &out)?;
            }
            let path = index::write_signed(&index, &key, &out)?;
            println!(
                "added {version} for {} to {}",
                entries
                    .iter()
                    .map(|fragment| fragment.target.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                path.display()
            );
        }
        Task::Yank {
            version,
            undo,
            current,
            key,
            official,
            out,
        } => {
            let key = SigningKey::load(&key)?;
            if official {
                key.require_official()?;
            }
            let mut index = index::current_index(&current, &key)?;
            let out = out.unwrap_or(current);
            index::set_yanked(&mut index, &version, !undo)?;
            let path = index::write_signed(&index, &key, &out)?;
            let what = if undo { "unyanked" } else { "yanked" };
            println!("{what} {version} in {}", path.display());
        }
        Task::PreCommit => {
            let report = pre_commit::pre_commit(commit_msg::root()?.as_ref())?;
            print_report(&report, "the commit")?;
        }
        Task::CommitMsg { file } => {
            let message = std::fs::read_to_string(&file)?;
            let crates = commit_msg::crate_names(commit_msg::root()?.as_ref())?;
            let report = commit_msg::check(&message, &crates, &commit_msg::staged_changes()?);
            print_report(&report, "the commit message")?;
        }
        Task::PrePush => {
            let refs = std::io::read_to_string(std::io::stdin())?;
            print_report(&pre_push::check(&refs), "the push")?;
        }
        Task::Language => {
            let report = language::language(commit_msg::root()?.as_ref())?;
            print_report(&report, "a comment or document")?;
        }
        Task::CheckVersions => {
            let report = versions::check_versions()?;
            print_findings(
                &report,
                "the crates break the rules in docs/design/toolchains.md, \"Keeping releases in \
                 lockstep\"",
            )?;
        }
        Task::PrMessage { base } => {
            let title = std::env::var("PR_TITLE").map_err(|e| format!("PR_TITLE: {e}"))?;
            let description = std::env::var("PR_BODY").unwrap_or_default();
            let crates = commit_msg::crate_names(commit_msg::root()?.as_ref())?;
            let changes = commit_msg::changes_since(&base)?;
            let report = commit_msg::check_pull_request(&title, &description, &crates, &changes);
            print_report(&report, "the title or description of the pull request")?;
        }
    }
    Ok(())
}

/// Prints what `report` found in `what`, and fails if that has errors.
fn print_report(report: &Report, what: &str) -> xtask::Result<()> {
    let failure = format!("{what} breaks the rules in CONTRIBUTING.md");
    print_findings(report, &failure)
}

/// Prints what `report` found, and fails with `failure` if that has errors.
fn print_findings(report: &Report, failure: &str) -> xtask::Result<()> {
    // GitHub shows lines written so on the page of the run.
    let (start, end) = match std::env::var_os("GITHUB_ACTIONS") {
        Some(_) => ("::", "::"),
        None => ("", ": "),
    };
    for warning in &report.warnings {
        eprintln!("{start}warning{end}{warning}");
    }
    for error in &report.errors {
        eprintln!("{start}error{end}{error}");
    }
    if !report.errors.is_empty() {
        return Err(failure.into());
    }
    Ok(())
}
