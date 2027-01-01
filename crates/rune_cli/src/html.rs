//! `rune run` for projects of the runtime `html`: web exports of other engines, which are served to
//! the user's browser (see `docs/design/web-exports.md`). It takes no toolchain.

use crate::html_saves;
use rpak::ASSETS_DIR;
use rpak_html_server::{Address, Server};
use rpak_saves::{Files, GameId};
use rpak_site::{RUNTIME_NAME, Settings, Site, VERSION};
use rune_manifest::{MANIFEST_FILE_NAME, Manifest};
use std::path::Path;
use std::process::{Command, Stdio};

/// Environment variable that, set to `0`, leaves opening the page to the user, as with
/// `rune run --web`.
const OPEN_ENV: &str = "RUNE_WEB_OPEN";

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

/// Serves the project in `dir`, and opens it, until the process is stopped.
pub fn run(dir: &Path, source: &Source) -> Result<(), String> {
    // Links and `..` out of the way: the address follows from the path, and saves from that.
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    let (site, game) = match source {
        Source::Directory => {
            let project = load(&dir)?;
            if project.excluded > 0 {
                let excluded = project.excluded;
                println!("Left out of assets, as `rune pack` does: {excluded} file(s)");
            }
            (project.site, GameId::of_directory(&dir))
        }
        Source::File { sha256 } => {
            let (site, name) = load_unpacked(&dir)?;
            let home = scribe::RuneHome::from_env().map_err(|e| e.to_string())?;
            let game = html_saves::choose(&Files::new(home.html_dir()), &name, sha256)?;
            (site, game)
        }
    };
    let server = Server::bind(&Address::of(game.hash()), dir.join(ASSETS_DIR), site)
        .map_err(|e| e.to_string())?
        .on_error(|e| eprintln!("error: {e}"));
    let url = server.url();
    println!("Open {url}");
    let server = match source {
        Source::Directory => {
            println!("Reload the page to see changes; press Ctrl+C to stop.");
            // The engine may have exported other files since.
            server.reload_with(move || load(&dir).map(|project| project.site))
        }
        Source::File { .. } => {
            println!("Press Ctrl+C to stop.");
            server
        }
    };
    if std::env::var(OPEN_ENV).as_deref() != Ok("0") {
        open(&url);
    }
    server.run();
    Ok(())
}

/// A project directory.
struct Project {
    site: Site,
    /// How many of its assets are left out.
    excluded: usize,
}

fn load(dir: &Path) -> Result<Project, String> {
    let (_, settings) = read(dir)?;
    let (files, excluded) = rpak::list_assets(dir).map_err(|e| e.to_string())?;
    let site = Site::new(settings, files).map_err(|e| e.to_string())?;
    Ok(Project {
        site,
        excluded: excluded.len(),
    })
}

/// What the rpak unpacked in `dir` is served as, and the name of its project.
fn load_unpacked(dir: &Path) -> Result<(Site, String), String> {
    let (manifest, settings) = read(dir)?;
    let (mut files, hidden) = rpak::list_assets(dir).map_err(|e| e.to_string())?;
    // What was to be left out is not in it: all that is there was packed on purpose.
    let in_assets = |file: &rpak::Excluded| {
        let path = file.path.strip_prefix(ASSETS_DIR)?.strip_prefix('/')?;
        Some(path.to_owned())
    };
    files.extend(hidden.iter().filter_map(in_assets));
    let site = Site::new(settings, files).map_err(|e| e.to_string())?;
    Ok((site, manifest.project.name))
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
