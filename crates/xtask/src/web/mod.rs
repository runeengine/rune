//! `cargo xtask-web`: builds what runs Rune in browsers, then tests and measures it in one. See
//! `docs/design/web.md`.
//!
//! What this needs is only built with the feature `web`, which the alias in `.cargo/config.toml`
//! turns on.

mod bench;
mod browser;
mod bundle;
mod command_line;
mod export;
mod pack;
mod script;
mod site;
mod test;
mod types;

use crate::Result;
use clap::Subcommand;
use site::Site;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Subcommand)]
pub enum Task {
    /// Build the page and the demo in target/web/www, and what `rune run --web` starts
    Bundle {
        /// Smaller, and compressed too, for a site to serve: takes minutes longer
        #[arg(long)]
        dist: bool,
        /// Where what `rune run --web` starts goes, as `web`: target/debug by default
        toolchain: Option<PathBuf>,
    },
    /// Run rpaks in the page, and check what they do. Takes Chrome, Chromium or Edge: the one
    /// `CHROME` names, or else what is installed
    Test {
        /// Where to put a picture of the demo
        #[arg(long)]
        screenshot: Option<PathBuf>,
    },
    /// Measure how long mods take, in the same browser
    Bench,
    /// Serve the page on this machine
    Serve {
        #[arg(default_value_t = 8080)]
        port: u16,
        /// Another directory than what was built, such as an export
        dir: Option<PathBuf>,
    },
    /// Check the types of the TypeScript, and those sites get. Takes `tsc`, which `cargo xtask
    /// setup` installs
    Types,
}

#[tokio::main]
pub async fn run(task: Task) -> Result<()> {
    match task {
        Task::Bundle { dist, toolchain } => bundle::run(toolchain, dist),
        Task::Test { screenshot } => test::run(screenshot.as_deref()).await,
        Task::Bench => bench::run().await,
        Task::Serve { port, dir } => serve(port, dir),
        Task::Types => types::run(),
    }
}

fn serve(port: u16, dir: Option<PathBuf>) -> Result<()> {
    let query = if dir.is_some() {
        ""
    } else {
        "?rpak=hello_web.rpak"
    };
    let site = Site::serve(&dir.unwrap_or_else(www), port)?;
    println!("{}{query}", site.url);
    loop {
        std::thread::park();
    }
}

fn repository() -> &'static Path {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent();
    crates
        .and_then(Path::parent)
        .expect("this crate is in `crates`")
}

/// The project that is run.
fn demo() -> PathBuf {
    repository().join("examples/projects/hello_web")
}

/// The crate of the mods that are measured and tested.
fn bench_mod() -> PathBuf {
    repository().join("crates/xtask/mods/bench")
}

/// What was built.
fn www() -> PathBuf {
    repository().join(bundle::WWW)
}

/// Runs a command to its end, and returns what it wrote to stdout. If it fails, the error has all it
/// wrote.
fn output(command: &mut Command) -> Result<String> {
    let name = command.get_program().display().to_string();
    let output = command
        .output()
        .map_err(|e| format!("cannot run {name}: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        return Ok(stdout);
    }
    let args: Vec<_> = command.get_args().map(OsStr::to_string_lossy).collect();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let (args, status) = (args.join(" "), output.status);
    Err(format!("`{name} {args}` failed: {status}\n{stdout}{stderr}").into())
}

/// Fails if `result` did not, or with an error that does not have `expected` in it.
fn fails_with<T>(result: Result<T>, expected: &str) -> Result<()> {
    match result {
        Ok(_) => Err(format!("this should have failed with `{expected}`").into()),
        Err(e) if e.to_string().contains(expected) => Ok(()),
        Err(e) => Err(format!("this should have failed with `{expected}`, not: {e}").into()),
    }
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, actual: &T, expected: &T) -> Result<()> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("{what}: expected {expected:?}, not {actual:?}").into())
    }
}
