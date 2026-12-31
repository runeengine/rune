//! `rune run` for projects of the runtime `html`: web exports of other engines, which are served to
//! the user's browser (see `docs/design/web-exports.md`). It takes no toolchain.

use rpak::ASSETS_DIR;
use rpak_site::{RUNTIME_NAME, Range, Request, Settings, Site, VERSION};
use rune_manifest::{MANIFEST_FILE_NAME, Manifest};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, RwLock};
use tiny_http::{Header, Response, Server};

/// Environment variable that, set to `0`, leaves opening the page to the user, as with
/// `rune run --web`.
const OPEN_ENV: &str = "RUNE_WEB_OPEN";

/// The ports that games are at: none that browsers refuse, nor that systems give out by themselves.
const PORTS: std::ops::Range<u16> = 20_000..30_000;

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

/// Serves the project in `dir`, and opens it, until the process is stopped.
pub fn run(dir: &Path) -> Result<(), String> {
    // Links and `..` out of the way: the address follows from the path, and saves from that.
    let dir = dir
        .canonicalize()
        .map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    let (site, excluded) = load(&dir)?;
    if excluded > 0 {
        println!("Left out of assets, as `rune pack` does: {excluded} file(s)");
    }

    let address = Address::of("directory", dir.as_os_str().as_encoded_bytes());
    let server = Server::http((Ipv4Addr::LOCALHOST, address.port)).map_err(|e| {
        format!(
            "cannot serve the game at port {}: {e}\nIt is always at this port, since browsers keep \
             saves by address. Is the game running already?",
            address.port
        )
    })?;
    let url = format!("http://{}{}", address.host(), site.entry());
    println!("Open {url}");
    println!("Reload the page to see changes; press Ctrl+C to stop.");
    if std::env::var(OPEN_ENV).as_deref() != Ok("0") {
        open(&url);
    }

    let host = Arc::new(Host {
        assets: dir.join(ASSETS_DIR),
        dir,
        address: address.host(),
        site: RwLock::new(site),
    });
    for request in server.incoming_requests() {
        let host = Arc::clone(&host);
        // Browsers stop reading audio and video that they have enough of, which must not keep other
        // files waiting. A page that goes away before it has everything is no reason to stop.
        std::thread::spawn(move || host.respond(request));
    }
    Ok(())
}

/// What the project in `dir` is served as, and how many of its assets are left out.
fn load(dir: &Path) -> Result<(Site, usize), String> {
    let path = dir.join(MANIFEST_FILE_NAME);
    let toml = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let manifest: Manifest = toml.parse().map_err(|e| format!("{e}"))?;
    check(&manifest)?;
    let settings =
        Settings::from_manifest(&toml).map_err(|e| format!("failed to parse manifest: {e}"))?;
    let (files, excluded) = rpak::list_assets(dir).map_err(|e| e.to_string())?;
    let site = Site::new(settings, files).map_err(|e| e.to_string())?;
    Ok((site, excluded.len()))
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

/// Where a game is, which is where the browser keeps its saves: always the same for the same game, and
/// never for another.
struct Address {
    id: String,
    port: u16,
}

impl Address {
    /// That of the game called `name` among those from the same `source`.
    fn of(source: &str, name: &[u8]) -> Self {
        let hash = Sha256::new()
            .chain_update(source)
            .chain_update([0])
            .chain_update(name)
            .finalize();
        Self {
            id: hash[..16].iter().map(|b| format!("{b:02x}")).collect(),
            port: PORTS.start
                + u16::from_be_bytes([hash[16], hash[17]]) % (PORTS.end - PORTS.start),
        }
    }

    fn host(&self) -> String {
        format!("{}.localhost:{}", self.id, self.port)
    }
}

struct Host {
    dir: PathBuf,
    assets: PathBuf,
    address: String,
    site: RwLock<Site>,
}

impl Host {
    fn respond(&self, request: tiny_http::Request) -> io::Result<()> {
        let value = |name: &'static str| {
            let header = request.headers().iter().find(|h| h.field.equiv(name));
            header.map(|header| header.value.as_str())
        };
        // A site can make its own name lead here, and would then read the game as if it were its.
        if value("Host") != Some(self.address.as_str()) {
            return request.respond(Response::empty(403));
        }
        // The engine may have exported other files since.
        if self.site().is_entry(request.url()) {
            match load(&self.dir) {
                Ok((site, _)) => *self.site.write().unwrap_or_else(|e| e.into_inner()) = site,
                Err(e) => {
                    eprintln!("error: {e}");
                    return request.respond(Response::from_string(e).with_status_code(500));
                }
            }
        }

        let site = self.site();
        let method = request.method().to_string();
        let answer = site.answer(&Request {
            method: &method,
            target: request.url(),
            service_worker: value("Service-Worker").is_some(),
        });
        let mut headers: Vec<_> = answer
            .headers
            .iter()
            .map(|(name, value)| header(name, value))
            .collect();
        headers.push(header("Cache-Control", "no-store"));
        // Other pages that are open have no use for the files.
        headers.push(header("Cross-Origin-Resource-Policy", "same-origin"));
        let file = answer.file.map(|file| self.assets.join(file));
        let wanted = value("Range")
            .filter(|_| answer.ranges && method == "GET")
            .map(str::to_owned);
        let status = answer.status;
        // Not kept while sending, which can take as long as the game runs.
        drop(site);

        let Some(path) = file else {
            return request.respond(Response::new(
                status.into(),
                headers,
                io::empty(),
                Some(0),
                None,
            ));
        };
        let opened = File::open(&path).and_then(|file| Ok((file.metadata()?.len(), file)));
        let (size, mut file) = match opened {
            Ok(opened) => opened,
            Err(e) => {
                eprintln!("error: cannot read {}: {e}", path.display());
                return request.respond(Response::empty(500));
            }
        };
        let (status, length) = match rpak_site::range(wanted.as_deref(), size) {
            Range::Whole => (status, size),
            Range::Part { first, last } => {
                file.seek(SeekFrom::Start(first))?;
                let range = format!("bytes {first}-{last}/{size}");
                headers.push(header("Content-Range", &range));
                (206, last - first + 1)
            }
            Range::Unsatisfiable => {
                headers.push(header("Content-Range", &format!("bytes */{size}")));
                (416, 0)
            }
        };
        let length_hint = usize::try_from(length).ok();
        // Never in chunks, which do not say how much there is: games show how far they are with it.
        let response = Response::new(status.into(), headers, file.take(length), length_hint, None)
            .with_chunked_threshold(usize::MAX);
        request.respond(response)
    }

    fn site(&self) -> std::sync::RwLockReadGuard<'_, Site> {
        self.site.read().unwrap_or_else(|e| e.into_inner())
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("the headers here are ASCII")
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_has_an_address_of_its_own() {
        let address = |source, name: &str| Address::of(source, name.as_bytes()).host();
        assert_eq!(
            address("directory", "/games/a"),
            address("directory", "/games/a")
        );
        assert_ne!(
            address("directory", "/games/a"),
            address("directory", "/games/b")
        );
        assert_ne!(address("directory", "a"), address("file", "a"));

        let address = Address::of("directory", b"/games/a");
        assert_eq!(address.id.len(), 32);
        assert!(PORTS.contains(&address.port));
    }
}
