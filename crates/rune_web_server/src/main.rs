//! `rune-web-server`: what `rune run --web` starts, in place of `rune-rt` and by the same contract
//! (see [`rune_toolchain::Launch`]).
//!
//! It serves the page that runs rpaks (`www`, next to this executable) and the project as an
//! rpak, on this machine only, and opens the page. The project is packed again each time the page
//! asks for it, so that reloading the page shows what changed.
//!
//! `rune-web-server export` is for sites instead: it writes the page to a directory.

mod export;

use rpak::Package;
use rune_manifest::PROJECT_FILES;
use rune_toolchain::{EXIT_FAILURE, EXIT_USAGE, Launch, ModList};
use std::collections::HashMap;
use std::error::Error;
use std::fs::File;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use tiny_http::{Header, Request, Response, Server};

/// Tried first, so that the page is at the same origin the next time: its private file system,
/// where compiled mods are kept, belongs to that.
const PORT: u16 = 7863;

/// Environment variable that, set to `0`, leaves opening the page to the user.
const OPEN_ENV: &str = "RUNE_WEB_OPEN";

const RPAK: &str = "project.rpak";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if export::is_asked_for(&args) {
        return finish(www().and_then(|www| export::run(&www)));
    }
    let launch = match Launch::parse(args) {
        Ok((_contract, launch)) => launch,
        Err(e) => {
            eprintln!("rune-web-server: {e}");
            eprintln!(
                "rune-web-server is started by the `rune` command; use `rune run --web` instead."
            );
            return ExitCode::from(EXIT_USAGE);
        }
    };
    finish(serve(&launch))
}

fn finish(result: Result<(), Box<dyn Error>>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(EXIT_FAILURE)
        }
    }
}

/// Where the page is.
fn www() -> Result<PathBuf, Box<dyn Error>> {
    Ok(std::env::current_exe()?.with_file_name("www"))
}

fn serve(launch: &Launch) -> Result<(), Box<dyn Error>> {
    if launch.minimal {
        return Err("a browser cannot run a project without a window".into());
    }
    if !launch.args.is_empty() {
        eprintln!("warning: a project in a browser gets no arguments");
    }
    let files = files(&www()?)?;
    // Here rather than in the page, if it cannot be packed.
    let (_, excluded) = pack(launch)?;
    if excluded > 0 {
        println!("Left out of assets, as `rune pack` does: {excluded} file(s)");
    }

    let server = Server::http((Ipv4Addr::LOCALHOST, PORT))
        .or_else(|_| Server::http((Ipv4Addr::LOCALHOST, 0)))
        .map_err(|e| format!("cannot serve the page: {e}"))?;
    let address = server.server_addr().to_ip().ok_or("not an IP address")?;
    let url = format!("http://{address}/?rpak={RPAK}&development");
    println!("Open {url}");
    println!("Reload the page to see changes; press Ctrl+C to stop.");
    if std::env::var(OPEN_ENV).as_deref() != Ok("0") {
        open(&url);
    }

    for request in server.incoming_requests() {
        // A page that goes away before it has everything is no reason to stop.
        let _ = respond(request, address, &files, launch);
    }
    Ok(())
}

fn respond(
    request: Request,
    address: SocketAddr,
    files: &HashMap<String, PathBuf>,
    launch: &Launch,
) -> std::io::Result<()> {
    // A site can make its own name lead here, and would then read the project as if it were its.
    let host = request.headers().iter().find(|h| h.field.equiv("Host"));
    let ours = [address.to_string(), format!("localhost:{}", address.port())];
    if !host.is_some_and(|host| ours.iter().any(|name| host.value == name.as_str())) {
        return request.respond(Response::empty(403));
    }

    let path = request.url().split('?').next().unwrap_or_default();
    if path.strip_prefix('/') == Some(RPAK) {
        return match pack(launch) {
            Ok((archive, _)) => request.respond(
                Response::from_data(archive).with_header(header("Cache-Control", "no-store")),
            ),
            Err(e) => {
                eprintln!("error: {e}");
                request.respond(Response::from_string(e.to_string()).with_status_code(500))
            }
        };
    }
    let path = if path == "/" { "/index.html" } else { path };
    let Some(file) = files.get(path) else {
        return request.respond(Response::empty(404));
    };
    let kind = match file.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html",
        Some("js") => "text/javascript",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    };
    let cache = if is_named_by_contents(path) {
        "max-age=31536000, immutable"
    } else {
        // Another version of Rune may be at this address the next time.
        "no-store"
    };
    let response = Response::from_file(File::open(file)?)
        .with_header(header("Content-Type", kind))
        .with_header(header("Cache-Control", cache));
    request.respond(response)
}

/// Whether what is at `path` never changes: the directories in `pkg` are named by their contents.
fn is_named_by_contents(path: &str) -> bool {
    path.strip_prefix("/pkg/")
        .is_some_and(|path| path.contains('/'))
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("the headers here are ASCII")
}

/// The project as an rpak, with the mods the front resolved, and how many assets are left out.
fn pack(launch: &Launch) -> Result<(Vec<u8>, usize), Box<dyn Error>> {
    let list = match &launch.mods {
        Some(path) => ModList::read(path)?,
        None => ModList::default(),
    };
    let declared = rune_manifest::read_manifest(&launch.project_dir)?.mods;
    let mods = list
        .mods
        .into_iter()
        .map(|module| {
            // Those that only other mods depend on have an id that is no alias.
            let alias = Some(module.id).filter(|id| declared.contains_key(id));
            Ok((alias, rmod::Package::from_mod_dir(module.dir)?))
        })
        .collect::<Result<Vec<_>, rmod::Error>>()?;
    let (package, excluded) = Package::from_project_dir(&launch.project_dir, PROJECT_FILES, mods)?;
    Ok((package.to_archive(), excluded.len()))
}

/// The files of the page in `www`, by their path in its address.
fn files(www: &Path) -> Result<HashMap<String, PathBuf>, String> {
    let mut files = HashMap::new();
    list(www, "/", &mut files)?;
    Ok(files)
}

/// Adds the files in `dir` to `files`, by their path in the page's address after `prefix`.
fn list(dir: &Path, prefix: &str, files: &mut HashMap<String, PathBuf>) -> Result<(), String> {
    let error = |e| format!("{}: {e}", dir.display());
    for entry in std::fs::read_dir(dir).map_err(error)? {
        let path = entry.map_err(error)?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if path.is_dir() {
            list(&path, &format!("{prefix}{name}/"), files)?;
        } else {
            files.insert(format!("{prefix}{name}"), path);
        }
    }
    Ok(())
}

/// Opens `url` in the user's browser, if there is a way to: it has been printed anyway.
fn open(url: &str) {
    let mut command = if cfg!(target_os = "windows") {
        // Not `start`, for which `&` would have to be escaped.
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else if cfg!(target_os = "macos") {
        Command::new("open")
    } else {
        Command::new("xdg-open")
    };
    let _ = command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}
