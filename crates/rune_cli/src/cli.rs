mod styles;

use clap::{Args, Parser, Subcommand, ValueEnum, ValueHint};
use scribe::output::Output;
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Args)]
pub struct GlobalOptions {
    /// Sets a custom config file
    #[arg(short, long, value_name = "FILE", global = true)]
    pub config: Option<PathBuf>,

    /// Turn debugging information on
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    pub debug: u8,

    /// Turn off debugging information
    #[arg(short, long, global = true)]
    pub quiet: bool,
}

#[derive(Parser)]
#[command(version, about, long_about = None)]
#[command(styles = styles::STYLES)]
#[command(override_usage = "rune [+TOOLCHAIN] [OPTIONS] <COMMAND>")]
#[command(
    after_help = "+TOOLCHAIN runs `rune run` with an installed version (such as +0.4) or a linked \
                  toolchain (such as +dev)."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
    #[clap(flatten)]
    pub global: GlobalOptions,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Start a Rune project in a new directory
    New(NewArgs),
    /// Start a Rune project in a directory that is there, keeping its files
    Init(InitArgs),
    /// Run a Rune project
    Run(RunArgs),
    /// Find what is wrong with a Rune project, without starting it
    Check(CheckArgs),
    /// Pack a Rune project into an rpak: one file, with its mods and assets, for `rune run`
    Pack(PackArgs),
    /// Write and show the configs of a project's mods
    Config(ConfigArgs),
    /// Look into an rpak, and manage those `rune run` unpacked
    Rpak(RpakArgs),
    /// Manage mods declared in rune.toml
    Scribe(scribe::cli::ScribeArgs),
    /// Manage the Rune runtimes installed or linked side by side
    Toolchain(ToolchainArgs),
    /// Print a script or spec by which a shell, or a tool for shells, completes the rune command
    Completions(CompletionsArgs),
    /// Manage the rune command itself
    #[command(name = "self")]
    SelfCommand(SelfArgs),
}

#[derive(Args)]
pub struct NewArgs {
    /// Directory to make for the project
    #[arg(value_hint = ValueHint::DirPath)]
    pub path: PathBuf,

    /// Name of the project. Defaults to the directory's.
    #[arg(long)]
    pub name: Option<String>,

    /// Start from a copy of the project in a Git repository: OWNER/REPO or OWNER/REPO/DIR on
    /// GitHub, or a URL or path (such as ./template). Needs Git
    #[arg(long, value_name = "REPOSITORY")]
    pub template: Option<String>,

    /// Directory of the project in the template's repository. Defaults to its root
    #[arg(long, requires = "template")]
    pub dir: Option<String>,

    /// Tag or branch of the template to copy. Defaults to its default branch
    #[arg(long, requires = "template")]
    pub tag: Option<String>,
}

#[derive(Args)]
pub struct InitArgs {
    /// Directory to start the project in. Defaults to the current directory.
    #[arg(value_hint = ValueHint::DirPath)]
    pub path: Option<PathBuf>,

    /// Name of the project. Defaults to the directory's.
    #[arg(long)]
    pub name: Option<String>,
}

#[derive(Args)]
pub struct RunArgs {
    /// Path of the project directory or rpak to run (relative or absolute).
    /// Defaults to the current directory.
    pub path: Option<PathBuf>,

    /// Run without window/rendering (headless)
    #[arg(long)]
    pub minimal: bool,

    /// Run in a browser instead of a window (experimental: no release of the runtime can yet,
    /// only a local build)
    #[arg(long, conflicts_with_all = ["minimal", "args"])]
    pub web: bool,

    /// Do not look for a newer runtime release nor download missing mods (also
    /// RUNE_OFFLINE=1)
    #[arg(long)]
    pub offline: bool,

    /// Do not build the project's own mods written in Rust: use their components as they are
    #[arg(long)]
    pub no_build: bool,

    /// Arguments to pass to the project, after `--`
    #[arg(last = true)]
    pub args: Vec<OsString>,
}

#[derive(Args)]
pub struct CheckArgs {
    /// Path of the project directory. Defaults to the current directory.
    #[arg(value_hint = ValueHint::DirPath)]
    pub path: Option<PathBuf>,

    /// Do not download missing mods (also RUNE_OFFLINE=1)
    #[arg(long)]
    pub offline: bool,

    /// Do not build the project's own mods written in Rust: use their components as they are
    #[arg(long)]
    pub no_build: bool,

    #[command(flatten)]
    pub output: Output,
}

#[derive(Args)]
pub struct PackArgs {
    /// Path of the project directory to pack. Defaults to the current directory.
    #[arg(value_hint = ValueHint::DirPath)]
    pub path: Option<PathBuf>,

    /// File to write, replaced if it exists. Defaults to <NAME>-<VERSION>.rpak in the current
    /// directory
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,

    /// Do not download missing mods (also RUNE_OFFLINE=1)
    #[arg(long)]
    pub offline: bool,

    /// Do not build the project's own mods written in Rust: use their components as they are
    #[arg(long)]
    pub no_build: bool,
}

#[derive(Args)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub command: ConfigCommand,
}

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Write a file to start from, config/<MOD>.toml, with every value a mod takes as a comment
    New {
        /// The mod, as [mods] in rune.toml calls it
        #[arg(value_name = "MOD")]
        module: String,
        #[command(flatten)]
        project: ConfigProject,
    },
    /// Show what each mod gets as its config, and where every value is from: the project, or a mod
    /// that depends on it
    Show {
        /// Only this mod, by what [mods] in rune.toml calls it or by its own name
        #[arg(value_name = "MOD")]
        module: Option<String>,
        #[command(flatten)]
        project: ConfigProject,
        #[command(flatten)]
        output: Output,
    },
}

/// The project that `rune config` is for.
#[derive(Args)]
pub struct ConfigProject {
    /// Path of the project directory. Defaults to the current directory
    #[arg(long, value_hint = ValueHint::DirPath)]
    pub project: Option<PathBuf>,
    /// Do not download missing mods (also RUNE_OFFLINE=1)
    #[arg(long)]
    pub offline: bool,
}

#[derive(Args)]
pub struct RpakArgs {
    #[command(subcommand)]
    pub command: RpakCommand,
}

#[derive(Subcommand)]
pub enum RpakCommand {
    /// Check an rpak and show what is in it, without unpacking or running it
    Inspect {
        /// The rpak
        file: PathBuf,
        /// List every file in it, with the size of each
        #[arg(long)]
        files: bool,
        #[command(flatten)]
        output: Output,
    },
    /// List the rpaks that are unpacked, with the hash and size of each
    List {
        #[command(flatten)]
        output: Output,
    },
    /// Remove unpacked rpaks; the .rpak files they came from are kept
    Remove {
        /// Which: NAME, NAME@VERSION, or the start of a hash, as `rune rpak list` shows
        #[arg(required = true, value_name = "RPAK")]
        rpaks: Vec<String>,
    },
    /// Remove every unpacked rpak that is not running; the .rpak files they came from are kept
    Clean {
        /// Only say what would be removed
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Args)]
pub struct ToolchainArgs {
    #[command(subcommand)]
    pub command: ToolchainCommand,
}

#[derive(Subcommand)]
pub enum ToolchainCommand {
    /// List installed and linked toolchains, and the one this project would use
    List {
        #[command(flatten)]
        output: Output,
    },
    /// Download and install the newest runtime matching a version requirement, or install
    /// one from a local archive
    Install {
        /// Versions to pick from, such as `0.3` (the newest 0.3.x) or `=0.3.2`
        #[arg(required_unless_present = "from", conflicts_with = "from")]
        requirement: Option<semver::VersionReq>,
        /// Install this runtime archive instead of downloading one, checked by its signature
        #[arg(long, value_name = "ARCHIVE")]
        from: Option<PathBuf>,
        /// The archive's signature; <ARCHIVE>.minisig by default
        #[arg(long, value_name = "SIGNATURE", requires = "from")]
        sig: Option<PathBuf>,
    },
    /// Use a local build of rune-rt as a toolchain, under a name (`rune +NAME run`)
    Link {
        /// Name of the toolchain, such as `dev`
        name: String,
        /// Directory holding the rune-rt executable, such as `target/debug`
        #[arg(value_hint = ValueHint::DirPath)]
        dir: PathBuf,
    },
    /// Forget a linked toolchain; the build itself is kept
    Unlink {
        /// Name of the toolchain
        name: String,
    },
    /// Remove an installed toolchain
    Remove {
        /// Version to remove, such as `0.3.2`
        version: semver::Version,
    },
    /// Remove installed toolchains that no project run so far would pick
    Gc {
        /// Only say what would be removed
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Args)]
pub struct CompletionsArgs {
    /// What to print them for
    pub format: CompletionFormat,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum CompletionFormat {
    /// A script for Bash
    Bash,
    /// A script for Elvish
    Elvish,
    /// A script for fish
    Fish,
    /// A script for PowerShell
    #[value(name = "powershell")]
    PowerShell,
    /// A script for Zsh
    Zsh,
    /// A spec for carapace, which completes commands in many shells
    Carapace,
    /// A spec for inshellisense, in the format of Fig
    Inshellisense,
    /// A spec for usage, which makes completions, documentation and man pages of it
    Usage,
}

#[derive(Args)]
pub struct SelfArgs {
    #[command(subcommand)]
    pub command: SelfCommand,
}

#[derive(Subcommand)]
pub enum SelfCommand {
    /// Uninstall the rune command, if Rune's installer installed it; otherwise say how to
    Uninstall {
        /// Do not ask: uninstall, and delete the runtimes, mods and registry tokens too
        #[arg(short, long)]
        yes: bool,
        /// Keep the installed runtimes, mods and registry tokens
        #[arg(long)]
        keep_data: bool,
        /// Only say what would be removed, without asking
        #[arg(long)]
        dry_run: bool,
    },
}
