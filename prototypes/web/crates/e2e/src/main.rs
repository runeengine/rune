//! Tests and measures the prototype, once it is built, in Chromium.
//!
//! ```sh
//! cargo run -p e2e -- test
//! ```
//!
//! Takes Chrome, Chromium or Edge: the one `CHROME` names, or else what is installed. `types`
//! takes `tsc`, the compiler of TypeScript: the one `cargo xtask setup` installs, or else that of
//! `PATH`.

mod bench;
mod browser;
mod command_line;
mod export;
mod pack;
mod site;
mod test;
mod types;

use clap::{Parser, Subcommand};
use site::Site;
use std::error::Error;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Parser)]
#[command(about = "Tests and measures the built prototype")]
struct Cli {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Run rpaks in the page, and check what they do
    Test {
        /// Where to put a picture of the demo
        #[arg(long)]
        screenshot: Option<PathBuf>,
    },
    /// Measure how long mods take
    Bench,
    /// Serve the page on this machine
    Serve {
        #[arg(default_value_t = 8080)]
        port: u16,
        /// Another directory than what was built, such as an export
        dir: Option<PathBuf>,
    },
    /// Check the types of the TypeScript, and those sites get. Takes `tsc`, which `cargo xtask setup` installs
    Types,
}

#[tokio::main]
async fn main() -> ExitCode {
    let result = match Cli::parse().task {
        Task::Test { screenshot } => test::run(screenshot.as_deref()).await,
        Task::Bench => bench::run().await,
        Task::Serve { port, dir } => serve(port, dir),
        Task::Types => types::run(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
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

/// The directory of the prototype.
fn web() -> &'static Path {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent();
    crates
        .and_then(Path::parent)
        .expect("this crate is in `crates`")
}

fn repository() -> &'static Path {
    let prototypes = web().parent();
    prototypes
        .and_then(Path::parent)
        .expect("the prototype is in `prototypes`")
}

/// What was built.
fn www() -> PathBuf {
    web().join("target/www")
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
