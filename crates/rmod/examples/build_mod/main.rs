//! Builds one of the mods in `crates/rmod/examples/build_mod/mods` into a mod directory.
//!
//! ```sh
//! rustup target add wasm32-wasip2
//! cargo run -p runeengine_rmod --example build_mod                          # builds `minimal_mod`
//! cargo run -p runeengine_rmod --example build_mod -- <MOD> [--out <DIR>]
//! ```
//!
//! `<MOD>` is the name of a directory in `mods` and defaults to `minimal_mod`. Each mod is a
//! standalone crate whose package name matches its directory name. It is compiled to a wasm
//! component for `wasm32-wasip2`, and the component is written as `<MOD>.wasm` next to the
//! mod's `rmod.toml`, the name its `mod.entry` must use.
//!
//! With `--out <DIR>`, `<DIR>` is also made a mod directory: `rmod.toml` and the component are
//! copied into it. For example, to update the mod used by the rune `minimal_run` example:
//!
//! ```sh
//! cargo run -p runeengine_rmod --example build_mod -- minimal_mod \
//!     --out crates/rune/examples/minimal_run/projects/hello_world/mods/minimal_mod
//! ```

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const DEFAULT_MOD: &str = "minimal_mod";
const TARGET: &str = "wasm32-wasip2";
const MANIFEST_FILE_NAME: &str = "rmod.toml";

fn mods_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join("build_mod")
        .join("mods")
}

/// The workspace's target directory, shared so that mods are not built from scratch.
fn target_dir() -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target"),
    }
}

/// Names of the directories in `mods`, sorted.
fn available_mods() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(mods_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

struct Args {
    name: String,
    out: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut name = None;
    let mut out = None;
    let mut args = std::env::args().skip(1);

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" => {
                let dir = args.next().ok_or("`--out` requires a directory")?;
                out = Some(PathBuf::from(dir));
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
            _ if name.is_none() => name = Some(arg),
            _ => return Err(format!("unexpected argument `{arg}`")),
        }
    }

    Ok(Args {
        name: name.unwrap_or_else(|| DEFAULT_MOD.to_owned()),
        out,
    })
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("failed to copy {} to {}: {e}", from.display(), to.display()))
}

fn build(args: &Args) -> Result<PathBuf, String> {
    let mod_dir = mods_dir().join(&args.name);
    if !mod_dir.join("Cargo.toml").is_file() {
        return Err(format!(
            "no mod `{}` in {}; available: {}",
            args.name,
            mods_dir().display(),
            available_mods().join(", ")
        ));
    }

    // `cargo run` tells the example which cargo started it.
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let target_dir = target_dir();
    let status = Command::new(cargo)
        .args(["build", "--release", "--target", TARGET, "--manifest-path"])
        .arg(mod_dir.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target_dir)
        .status()
        .map_err(|e| format!("failed to run cargo: {e}"))?;
    if !status.success() {
        return Err(format!("building `{}` failed ({status})", args.name));
    }

    // Cargo names the component after the package, with `-` replaced by `_`.
    let wasm_name = format!("{}.wasm", args.name.replace('-', "_"));
    let built = target_dir.join(TARGET).join("release").join(&wasm_name);
    copy(&built, &mod_dir.join(&wasm_name))?;

    let Some(out) = &args.out else {
        return Ok(mod_dir);
    };
    std::fs::create_dir_all(out).map_err(|e| format!("failed to create {}: {e}", out.display()))?;
    copy(
        &mod_dir.join(MANIFEST_FILE_NAME),
        &out.join(MANIFEST_FILE_NAME),
    )?;
    copy(&built, &out.join(&wasm_name))?;
    Ok(out.clone())
}

fn main() -> ExitCode {
    let result = parse_args().and_then(|args| build(&args));
    match result {
        Ok(dir) => {
            println!("Mod directory: {}", dir.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
