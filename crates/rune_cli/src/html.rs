//! `rune run` for projects of the runtime `html`: web exports of other engines, which are served to
//! a window of their own (see `docs/design/html-engine.md`) or the user's browser (see
//! `docs/design/web-exports.md`). It takes no toolchain.

use crate::html_saves;
use rpak::ASSETS_DIR;
use rpak_html_server::{Address, Server};
use rpak_saves::{Files, GameId};
use rpak_site::{RUNTIME_NAME, Settings, Site, VERSION};
use rune_manifest::{MANIFEST_FILE_NAME, Manifest};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Environment variable that, set to `0`, leaves opening the page to the user, as with
/// `rune run --web`.
const OPEN_ENV: &str = "RUNE_WEB_OPEN";

/// Environment variable with the directory of the engine to show games in, `rune-html` with the files of
/// CEF. There is none to download yet, so without it games are shown in the browser.
const ENGINE_ENV: &str = "RUNE_HTML_ENGINE";

/// Whether the project in `dir` is run here: it is for `html`, and not for Rune. One that cannot be
/// read is not, and fails as those of Rune do.
pub fn is_for(dir: &Path) -> bool {
    rune_manifest::read_manifest(dir).is_ok_and(|manifest| {
        manifest
            .compat
            .runtimes()
            .any(|(name, _)| name == RUNTIME_NAME)
            && rune_manifest::project_versions(&manifest).is_err()
    })
}

/// Where a project that is run comes from.
pub enum Source {
    /// A project directory.
    Directory,
    /// An rpak file, whose archive has the hash `sha256`, and which is unpacked.
    File { sha256: String },
}

/// Serves the project in `dir`, and opens it, until its window is closed or the process is stopped. With
/// `browser` it is opened in the user's browser even if there is an engine.
pub fn run(dir: &Path, source: &Source, browser: bool) -> Result<(), String> {
    let engine = std::env::var_os(ENGINE_ENV).filter(|engine| !engine.is_empty() && !browser);
    let engine = engine
        .map(|dir| Engine::find(Path::new(&dir)))
        .transpose()?;
    // Links and `..` out of the way: the address follows from the path, and saves from that.
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    let home = scribe::RuneHome::from_env().map_err(|e| e.to_string())?;
    let html_dir = home.html_dir();
    let (Project { site, project, .. }, game) = match source {
        Source::Directory => {
            let project = load(&dir)?;
            if project.excluded > 0 {
                let excluded = project.excluded;
                println!("Left out of assets, as `rune pack` does: {excluded} file(s)");
            }
            (project, GameId::of_directory(&dir))
        }
        Source::File { sha256 } => {
            let project = load_unpacked(&dir)?;
            let name = &project.project.name;
            let game = html_saves::choose(&Files::new(&html_dir), name, sha256)?;
            (project, game)
        }
    };
    let address = Address::of(game.hash());
    let server = Server::bind(&address, dir.join(ASSETS_DIR), site)
        .map_err(|e| e.to_string())?
        .on_error(|e| eprintln!("error: {e}"));
    let url = server.url();
    let author = matches!(source, Source::Directory);
    let server = if author {
        // The engine may have exported other files since.
        server.reload_with(move || load(&dir).map(|project| project.site))
    } else {
        server
    };

    if let Some(engine) = engine {
        if author {
            println!("Ctrl+R in the window shows changes, and F12 the developer tools.");
        }
        std::thread::spawn(|| server.run());
        let store = html_dir.join(address.id());
        return engine.show(&url, &store, project.display_name(), author);
    }
    println!("Open {url}");
    if author {
        println!("Reload the page to see changes; press Ctrl+C to stop.");
    } else {
        println!("Press Ctrl+C to stop.");
    }
    if std::env::var(OPEN_ENV).as_deref() != Ok("0") {
        open(&url);
    }
    server.run();
    Ok(())
}

/// What shows games in a window of their own.
struct Engine {
    exe: PathBuf,
}

impl Engine {
    /// The one in the directory `dir`.
    fn find(dir: &Path) -> Result<Self, String> {
        let exe = dir.join(format!("rune-html{}", std::env::consts::EXE_SUFFIX));
        if !exe.is_file() {
            return Err(format!(
                "{ENGINE_ENV} is set, and there is no {}",
                exe.display()
            ));
        }
        Ok(Self { exe })
    }

    /// Shows the page at `url` until its window is closed, with its saves in the directory `store`. An
    /// `author` can reload it, and look into it.
    fn show(&self, url: &str, store: &Path, title: &str, author: bool) -> Result<(), String> {
        let error = |e| format!("cannot run {}: {e}", self.exe.display());
        let mut command = Command::new(&self.exe);
        command
            .args(["--url", url, "--title", title, "--store"])
            .arg(store)
            // It closes the window when this is closed, which it is however this process ends.
            .stdin(Stdio::piped());
        if author {
            command.arg("--author");
        }
        let mut window = command.spawn().map_err(error)?;
        // Waiting would close what it holds itself.
        let _held = window.stdin.take();
        let status = window.wait().map_err(error)?;
        if !status.success() {
            return Err(format!("the window of the game ended with {status}"));
        }
        Ok(())
    }
}

/// What is run.
struct Project {
    site: Site,
    project: rune_manifest::Project,
    /// How many of its assets are left out.
    excluded: usize,
}

fn load(dir: &Path) -> Result<Project, String> {
    let (manifest, settings) = read(dir)?;
    let (files, excluded) = rpak::list_assets(dir).map_err(|e| e.to_string())?;
    let site = Site::new(settings, files).map_err(|e| e.to_string())?;
    Ok(Project {
        site,
        project: manifest.project,
        excluded: excluded.len(),
    })
}

/// Of an rpak, which is unpacked in `dir`.
fn load_unpacked(dir: &Path) -> Result<Project, String> {
    let (manifest, settings) = read(dir)?;
    let (mut files, hidden) = rpak::list_assets(dir).map_err(|e| e.to_string())?;
    // What was to be left out is not in it: all that is there was packed on purpose.
    let in_assets = |file: &rpak::Excluded| {
        let path = file.path.strip_prefix(ASSETS_DIR)?.strip_prefix('/')?;
        Some(path.to_owned())
    };
    files.extend(hidden.iter().filter_map(in_assets));
    let site = Site::new(settings, files).map_err(|e| e.to_string())?;
    Ok(Project {
        site,
        project: manifest.project,
        excluded: 0,
    })
}

/// Checks the project in `dir` by what [`run`] does.
pub fn check_to_run(dir: &Path) -> Result<(), String> {
    load(dir).map(|_| ())
}

/// Checks the project in `dir` before it is packed, by what only matters to whoever makes it and by
/// what [`run`] does.
pub fn check_to_pack(dir: &Path) -> Result<(), String> {
    let (_, settings) = read(dir)?;
    load(dir)?;
    let entry = Path::new(&settings.entry).extension();
    if !entry.is_some_and(|extension| extension.eq_ignore_ascii_case("html")) {
        return Err(format!(
            "the page to open, {:?}, is not an .html file",
            settings.entry
        ));
    }
    let toml = read_toml(dir)?;
    let unknown = Settings::unknown_fields(&toml).map_err(|e| e.to_string())?;
    if !unknown.is_empty() {
        return Err(format!(
            "[runtime.{RUNTIME_NAME}] in {MANIFEST_FILE_NAME} has fields that are not known, so \
             check how they are spelled: `{}`",
            unknown.join("`, `")
        ));
    }
    Ok(())
}

fn read_toml(dir: &Path) -> Result<String, String> {
    let path = dir.join(MANIFEST_FILE_NAME);
    std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// The manifest of the project in `dir`, if it can be run here, and its settings.
fn read(dir: &Path) -> Result<(Manifest, Settings), String> {
    let toml = read_toml(dir)?;
    let manifest: Manifest = toml.parse().map_err(|e| format!("{e}"))?;
    check(&manifest)?;
    let settings =
        Settings::from_manifest(&toml).map_err(|e| format!("failed to parse manifest: {e}"))?;
    Ok((manifest, settings))
}

fn check(manifest: &Manifest) -> Result<(), String> {
    let versions = manifest
        .compat
        .versions(RUNTIME_NAME)
        .map_err(|e| format!("the project {e}"))?;
    if let Some(versions) = versions.filter(|versions| !versions.matches(&VERSION)) {
        return Err(format!(
            "the project works with `{RUNTIME_NAME}` {versions}, and this `rune` has {VERSION}"
        ));
    }
    if !manifest.mods.is_empty() {
        return Err(format!(
            "a project for `{RUNTIME_NAME}` cannot have mods, which nothing would load: remove \
             them from [mods]"
        ));
    }
    Ok(())
}

/// Opens `url` in the user's browser, if there is a way to: it has been printed anyway.
fn open(url: &str) {
    let mut command = if cfg!(target_os = "windows") {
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
