//! `rune-rt`: the Rune runtime as an executable, one per installed Rune version.
//!
//! It is not meant to be run by hand: the `rune` front picks the toolchain a project needs
//! and starts its runtime as described by the front to runtime contract (see
//! [`rune_toolchain::Launch`]).

use rune::{ModSource, RunOptions, Rune};
use rune_toolchain::{
    EXIT_FAILURE, EXIT_USAGE, Launch, METADATA_ARG, ModList, SUPPORTED_CONTRACTS, runtime_metadata,
};
use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();

    // Outside the contract, so that any front, or a person, can ask what this runtime is.
    if args.len() == 1 && args[0] == "--version" {
        println!(
            "rune-rt {} (Rune runtime, contracts {}..={})",
            env!("CARGO_PKG_VERSION"),
            SUPPORTED_CONTRACTS.start(),
            SUPPORTED_CONTRACTS.end()
        );
        return ExitCode::SUCCESS;
    }
    if args.len() == 1 && args[0] == METADATA_ARG {
        return print_metadata();
    }

    let launch = match Launch::parse(args) {
        Ok((_contract, launch)) => launch,
        Err(e) => {
            eprintln!("rune-rt: {e}");
            eprintln!("rune-rt is started by the `rune` command; use `rune run` instead.");
            return ExitCode::from(EXIT_USAGE);
        }
    };

    // The mods the front resolved: the runtime resolves nothing itself.
    let mods = match &launch.mods {
        Some(path) => match ModList::read(path) {
            Ok(list) => list
                .mods
                .into_iter()
                .map(|module| ModSource {
                    name: module.id,
                    dir: module.dir,
                    entry: module.entry,
                })
                .collect(),
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(EXIT_FAILURE);
            }
        },
        None => Vec::new(),
    };
    let options = RunOptions {
        project_dir: launch.project_dir,
        minimal: launch.minimal,
        debug: launch.debug,
        args: launch.args,
        mods,
    };
    match Rune::new().with_options(options).run() {
        Ok(exit) if exit.is_success() => ExitCode::SUCCESS,
        // The contract has one exit code for every failure, so that the front can tell
        // them from `EXIT_USAGE`.
        Ok(_) => ExitCode::from(EXIT_FAILURE),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

/// Prints the `toolchain.toml` describing this runtime, with this executable's file name as
/// the executable: its directory is the toolchain directory.
fn print_metadata() -> ExitCode {
    let version = env!("CARGO_PKG_VERSION")
        .parse()
        .expect("the package version is a semantic version");
    let executable = std::env::current_exe()
        .ok()
        .and_then(|path| path.file_name().map(std::path::PathBuf::from));
    match executable {
        Some(executable) => {
            print!("{}", runtime_metadata(&version, executable));
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("rune-rt: cannot determine the path of this executable");
            ExitCode::FAILURE
        }
    }
}
