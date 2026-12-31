//! `rune-rt`: the Rune runtime as an executable, one per installed Rune version.
//!
//! It is not meant to be run by hand: the `rune` front picks the toolchain a project needs
//! and starts its runtime as described by the front to runtime contract (see
//! [`rune_toolchain::Launch`]).

use rune::{ModConfig, ModSource, RunOptions, Rune, Scenes};
use rune_toolchain::{
    EXIT_FAILURE, EXIT_USAGE, Launch, LaunchMod, METADATA_ARG, ModList, SUPPORTED_CONTRACTS,
    runtime_metadata,
};
use std::ffi::OsString;
use std::path::Path;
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
    let (mods, scenes) = match &launch.mods {
        Some(path) => match read_mods(path) {
            Ok(read) => read,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(EXIT_FAILURE);
            }
        },
        None => (Vec::new(), Scenes::default()),
    };
    let options = RunOptions {
        project_dir: launch.project_dir,
        minimal: launch.minimal,
        debug: launch.debug,
        args: launch.args,
        mods,
        scenes,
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

/// The mods in the list at `path`, with their configs, which are passed on as they are, and the scenes.
fn read_mods(path: &Path) -> Result<(Vec<ModSource>, Scenes), String> {
    let list = ModList::read(path).map_err(|e| e.to_string())?;
    let source = |module: LaunchMod| {
        let config = match module.name.zip(module.config) {
            Some((name, path)) => Some(ModConfig {
                name,
                json: std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?,
            }),
            None => None,
        };
        Ok(ModSource {
            name: module.id,
            dir: module.dir,
            entry: module.entry,
            config,
        })
    };
    let scenes = match &list.scenes {
        Some(path) => std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|json| Scenes::from_json(&json))
            .map_err(|e| format!("{}: {e}", path.display()))?,
        None => Scenes::default(),
    };
    let mods = list.mods.into_iter().map(source);
    Ok((mods.collect::<Result<_, String>>()?, scenes))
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
