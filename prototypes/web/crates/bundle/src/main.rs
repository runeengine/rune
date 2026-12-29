//! Builds the prototype in `target/www`: the page, the wasm modules and glue in its `pkg`, and the
//! demo's rpak. Then it puts what `rune run --web` starts in the toolchain directory given, `target/debug` of the
//! repository by default, as `web`.
//!
//! ```sh
//! cargo run -p bundle -- [--dist] [toolchain directory]
//! ```
//!
//! With `--dist` the wasm modules are smaller, and everything in `pkg` is there compressed
//! too, for a site to serve (`<file>.br`). It takes minutes longer.
//!
//! Needs rustup. Run it again after a change.

mod script;

use brotli::enc::BrotliEncoderParams;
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

/// What is built, as a site serves it.
const WWW: &str = "target/www";
/// The types of what is built, for tsconfig.base.json. Some are for sites too.
const TYPES: &str = "target/types/pkg";

fn main() -> ExitCode {
    let mut args: Vec<_> = std::env::args_os().skip(1).collect();
    let dist = args.first().is_some_and(|arg| arg == "--dist");
    if dist {
        args.remove(0);
    }
    if args.len() > 1
        || args
            .iter()
            .any(|arg| arg.to_string_lossy().starts_with('-'))
    {
        eprintln!("usage: bundle [--dist] [toolchain directory]");
        return ExitCode::FAILURE;
    }
    match build(args.pop().map(PathBuf::from), dist) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn build(toolchain: Option<PathBuf>, dist: bool) -> Result<()> {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = web.join("../..");
    let toolchain = match toolchain {
        Some(dir) => std::path::absolute(dir)?,
        None => root.join("target/debug"),
    };
    // Paths below are relative to here.
    std::env::set_current_dir(&web)?;

    run("rustup", ["target", "add", BROWSER, MOD])?;

    let profile = if dist { "dist" } else { "release" };
    let www = Path::new(WWW);
    let pkg = &www.join("pkg");
    let types = Path::new(TYPES);
    remove(www)?;
    remove(types)?;
    fs::create_dir_all(types)?;
    // One at a time: built together, each would get the features the others turn on.
    for (package, name) in [
        ("runeengine_rpak_web", "rpak"),
        ("compiler", "compiler"),
        ("runeengine_runtime_web", "runtime"),
    ] {
        cargo([
            "build",
            "--locked",
            "--profile",
            profile,
            "--target",
            BROWSER,
            "-p",
            package,
        ])?;
        Bindgen::new()
            .input_path(format!("target/{BROWSER}/{profile}/{package}.wasm"))
            .out_name(name)
            .web(true)?
            .typescript(true)
            .remove_name_section(true)
            .omit_default_module_path(false)
            .generate(pkg.join(name))?;
        // Only the names without hashes are known when types are checked.
        let file = format!("{name}.d.ts");
        fs::rename(pkg.join(name).join(&file), types.join(&file))?;
        fs::remove_file(pkg.join(name).join(format!("{name}_bg.wasm.d.ts")))?;
    }
    script::build(
        Path::new("crates/rpak_web/ts/worker.ts"),
        &pkg.join("rpak/worker.js"),
    )?;
    let host = pkg.join("runtime/wasvy_jco/js");
    fs::create_dir_all(&host)?;
    for name in ["host", "wasi"] {
        script::build(
            &Path::new("crates/wasvy_jco/ts").join(format!("{name}.ts")),
            &host.join(format!("{name}.js")),
        )?;
    }

    let rune = version(&root.join("crates/rune/Cargo.toml"))?;
    // What compiled mods are kept by: they fit only the compiler they were made with.
    let jco = id(&[pkg.join("compiler/compiler_bg.wasm"), host.join("host.js")])?;
    let rpak = name_by_contents(pkg, "rpak")?;
    let compiler = name_by_contents(pkg, "compiler")?;
    let runtime = name_by_contents(pkg, "runtime")?;
    fs::write(
        pkg.join("build.js"),
        format!(
            "export default {{\n  rune: \"{rune}\",\n  id: \"{rune}-{rpak}\",\n  \
             jco: \"jco-{jco}\",\n  rpak: \"{rpak}\",\n  compiler: \"{compiler}\",\n  \
             runtime: \"{runtime}\",\n}};\n"
        ),
    )?;
    fs::write(types.join("build.d.ts"), BUILD_TYPES)?;
    let page = Path::new("crates/rune_web_server/www");
    copy(&page.join("index.html"), &www.join("index.html"))?;
    script::build(&page.join("rune-web.ts"), &www.join("rune-web.js"))?;
    script::declare(&page.join("rune-web.ts"), &www.join("rune-web.d.ts"))?;
    script::declare(
        Path::new("crates/rpak_web/ts/prepared.ts"),
        &types.join("prepared.d.ts"),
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
        .args(["demo/hello_web", "--output"])
        .arg(www.join("hello_web.rpak"));
    check(&mut pack)?;

    if dist {
        compress(pkg)?;
    }
    // What `rune-web.d.ts` imports. Browsers never ask for these, so they are not compressed.
    for name in ["prepared.d.ts", "runtime.d.ts"] {
        copy(&types.join(name), &pkg.join(name))?;
    }
    cargo([
        "build",
        "--locked",
        "--release",
        "-p",
        "runeengine_web_server",
    ])?;
    let installed = toolchain.join("web");
    fs::create_dir_all(&installed)?;
    let server = format!("rune-web-server{}", std::env::consts::EXE_SUFFIX);
    copy(
        &Path::new("target/release").join(&server),
        &installed.join(&server),
    )
    .map_err(|e| format!("{e}\nIf `rune run --web` is running, stop it first."))?;
    let page = installed.join("www");
    remove(&page)?;
    // All but the demo.
    copy_dir(pkg, &page.join("pkg"))?;
    for name in ["index.html", "rune-web.js", "rune-web.d.ts"] {
        copy(&www.join(name), &page.join(name))?;
    }
    println!("installed {}", installed.display());
    Ok(())
}

/// The types of `build.js`.
const BUILD_TYPES: &str = r#"export interface Build {
  /** The version of Rune. */
  rune: string;
  /** Tells this build from others with the same version. */
  id: string;
  /** What mods compiled by this build are kept by. */
  jco: string;
  /** The directories in `pkg`. */
  rpak: string;
  compiler: string;
  runtime: string;
}
declare const build: Build;
export default build;
"#;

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

/// Renames the directory `name` in `pkg` to `<name>-<hash of what is in it>`, and returns that. What
/// is at such a path never changes, so browsers can keep it without asking again.
fn name_by_contents(pkg: &Path, name: &str) -> Result<String> {
    let dir = pkg.join(name);
    // Every file of a build has a name of its own, so the contents in order are enough.
    let named = format!("{name}-{}", id(&files(&dir)?)?);
    fs::rename(&dir, pkg.join(&named)).map_err(|e| at(&dir, e))?;
    Ok(named)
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

/// Puts `<file>.br` next to each file in `dir`.
fn compress(dir: &Path) -> Result<()> {
    let files = files(dir)?;
    // Each on a thread: the largest takes as long as all others together.
    std::thread::scope(|scope| {
        let threads: Vec<_> = files
            .iter()
            .map(|path| scope.spawn(|| compress_file(path).map_err(|e| at(path, e).to_string())))
            .collect();
        for (path, thread) in files.iter().zip(threads) {
            let (from, to) = thread.join().expect("compressing does not panic")?;
            let (from, to) = (from as f64 / 1e6, to as f64 / 1e6);
            println!("{}: {from:.2} MB, compressed {to:.2} MB", path.display());
        }
        Ok(())
    })
}

/// Returns the size before and after.
fn compress_file(path: &Path) -> std::io::Result<(usize, usize)> {
    let data = fs::read(path)?;
    let mut compressed = Vec::new();
    let params = BrotliEncoderParams {
        quality: 11,
        // The most every browser takes.
        lgwin: 24,
        size_hint: data.len(),
        ..Default::default()
    };
    brotli::BrotliCompress(&mut data.as_slice(), &mut compressed, &params)?;
    let mut name = path.as_os_str().to_owned();
    name.push(".br");
    fs::write(name, &compressed)?;
    Ok((data.len(), compressed.len()))
}

/// The files in `dir` and below, sorted.
fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            found.extend(files(&path)?);
        } else {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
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
