//! Builds the prototype: the wasm modules and glue in `www/pkg`, and the demo's rpak. Then it
//! puts what `rune run --web` starts in the toolchain directory given, `target/debug` of the
//! repository by default, as `web`.
//!
//! ```sh
//! cargo run -p bundle [toolchain directory]
//! ```
//!
//! Needs rustup. Run it again after a change.

use sha2::{Digest, Sha256};
use std::error::Error;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use wasm_bindgen_cli_support::Bindgen;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const BROWSER: &str = "wasm32-unknown-unknown";
const MOD: &str = "wasm32-wasip2";

fn main() -> ExitCode {
    match build(std::env::args_os().nth(1).map(PathBuf::from)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn build(toolchain: Option<PathBuf>) -> Result<()> {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("");
    let root = web.join("../..");
    let toolchain = match toolchain {
        Some(dir) => std::path::absolute(dir)?,
        None => root.join("target/debug"),
    };
    // Paths below are relative to here.
    std::env::set_current_dir(&web)?;

    run("rustup", ["target", "add", BROWSER, MOD])?;

    let pkg = Path::new("www/pkg");
    remove(pkg)?;
    // One at a time: built together, each would get the features the others turn on.
    for name in ["front", "compiler", "runtime"] {
        cargo([
            "build",
            "--locked",
            "--release",
            "--target",
            BROWSER,
            "-p",
            name,
        ])?;
        Bindgen::new()
            .input_path(format!("target/{BROWSER}/release/{name}.wasm"))
            .web(true)?
            .typescript(false)
            .remove_name_section(true)
            .omit_default_module_path(false)
            .generate(pkg)?;
    }
    let host = pkg.join("jco/js");
    fs::create_dir_all(&host)?;
    for name in ["host.js", "wasi.js"] {
        copy(&Path::new("jco/js").join(name), &host.join(name))?;
    }

    let rune = version(&root.join("crates/rune/Cargo.toml"))?;
    let front = id(&[pkg.join("front_bg.wasm")])?;
    // What compiled mods are kept by: they fit only the compiler they were made with.
    let jco = id(&[pkg.join("compiler_bg.wasm"), host.join("host.js")])?;
    fs::write(
        pkg.join("build.js"),
        format!(
            "export default {{ rune: \"{rune}\", id: \"{rune}-{front}\", jco: \"jco-{jco}\" }};\n"
        ),
    )?;

    let spinner = "demo/spinner/Cargo.toml";
    cargo([
        "build",
        "--locked",
        "--release",
        "--target",
        MOD,
        "--manifest-path",
        spinner,
    ])?;
    copy(
        &Path::new("demo/spinner/target")
            .join(MOD)
            .join("release/spinner.wasm"),
        Path::new("demo/hello_web/mods/spinner/spinner.wasm"),
    )?;
    let mut pack = Command::new(env!("CARGO"));
    pack.args(["run", "--quiet", "--manifest-path"])
        .arg(root.join("Cargo.toml"))
        .args(["-p", "runeengine_cli", "--", "pack", "--offline"])
        .args(["demo/hello_web", "--output", "www/hello_web.rpak"]);
    check(&mut pack)?;

    cargo(["build", "--locked", "--release", "-p", "rune-rt-web"])?;
    let installed = toolchain.join("web");
    fs::create_dir_all(&installed)?;
    let server = format!("rune-rt-web{}", std::env::consts::EXE_SUFFIX);
    copy(
        &Path::new("target/release").join(&server),
        &installed.join(&server),
    )
    .map_err(|e| format!("{e}\nIf `rune run --web` is running, stop it first."))?;
    let www = installed.join("www");
    remove(&www)?;
    copy_dir(pkg, &www.join("pkg"))?;
    for name in ["index.html", "rune-web.js", "worker.js"] {
        copy(&Path::new("www").join(name), &www.join(name))?;
    }
    println!("installed {}", installed.display());
    Ok(())
}

fn cargo<const N: usize>(args: [&str; N]) -> Result<()> {
    run(env!("CARGO"), args)
}

fn run<const N: usize>(command: &str, args: [&str; N]) -> Result<()> {
    check(Command::new(command).args(args))
}

fn check(command: &mut Command) -> Result<()> {
    let name = command.get_program().display().to_string();
    let status = command
        .status()
        .map_err(|e| format!("cannot run {name}: {e}"))?;
    if !status.success() {
        let args: Vec<_> = command.get_args().map(OsStr::to_string_lossy).collect();
        return Err(format!("`{name} {}` failed: {status}", args.join(" ")).into());
    }
    Ok(())
}

/// The version of the package with the `manifest`.
fn version(manifest: &Path) -> Result<String> {
    let toml = fs::read_to_string(manifest).map_err(|e| at(manifest, e))?;
    let version = toml
        .lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'));
    Ok(version
        .ok_or_else(|| at(manifest, "no version"))?
        .to_owned())
}

/// Tells apart what was built from other files.
fn id(paths: &[PathBuf]) -> Result<String> {
    let mut hash = Sha256::new();
    for path in paths {
        hash.update(fs::read(path).map_err(|e| at(path, e))?);
    }
    Ok(format!("{:x}", hash.finalize())[..16].to_owned())
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::copy(from, to)
        .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))?;
    Ok(())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            copy(&entry.path(), &to)?;
        }
    }
    Ok(())
}

/// Removes a directory this has built before, if it is there.
fn remove(dir: &Path) -> Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(at(dir, e)),
        _ => Ok(()),
    }
}

fn at(path: &Path, e: impl std::fmt::Display) -> Box<dyn Error> {
    format!("{}: {e}", path.display()).into()
}
