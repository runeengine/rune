//! Serves a web export of a game engine on this machine, by what [`rpak_site`] says (see
//! `docs/design/web-exports.md`).

mod address;

pub use address::Address;

use rpak_site::{Range, Request, Site};
use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tiny_http::{Header, Response};

type Reload = dyn Fn() -> Result<Site, String> + Send + Sync;
type OnError = dyn Fn(&str) + Send + Sync;

/// A game that is at its address, and is sent once the server [runs](Self::run).
pub struct Server {
    server: tiny_http::Server,
    host: Host,
}

impl Server {
    /// Takes the address for `site`, whose files are in the directory `assets`.
    pub fn bind(address: &Address, assets: PathBuf, site: Site) -> Result<Self, BindError> {
        let server =
            tiny_http::Server::http((Ipv4Addr::LOCALHOST, address.port())).map_err(|e| {
                BindError {
                    port: address.port(),
                    reason: e.to_string(),
                }
            })?;
        let host = Host {
            assets,
            address: address.host(),
            site: RwLock::new(site),
            reload: None,
            on_error: Box::new(|_| {}),
        };
        Ok(Self { server, host })
    }

    /// Asks `reload` for the game again whenever its page is loaded, for files that may change. What it
    /// says if it fails is sent in place of the page.
    #[must_use]
    pub fn reload_with(
        mut self,
        reload: impl Fn() -> Result<Site, String> + Send + Sync + 'static,
    ) -> Self {
        self.host.reload = Some(Box::new(reload));
        self
    }

    /// Tells `on_error` what went wrong while sending files. Without this nobody hears of it.
    #[must_use]
    pub fn on_error(mut self, on_error: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.host.on_error = Box::new(on_error);
        self
    }

    /// The page to open.
    pub fn url(&self) -> String {
        format!("http://{}{}", self.host.address, self.host.site().entry())
    }

    /// Answers requests, until the process ends.
    pub fn run(self) {
        let host = Arc::new(self.host);
        for request in self.server.incoming_requests() {
            let host = Arc::clone(&host);
            // Browsers stop reading audio and video that they have enough of, which must not keep other
            // files waiting. A page that goes away before it has everything is no reason to stop.
            std::thread::spawn(move || host.respond(request));
        }
    }
}

/// The address of a game cannot be taken. There is no other for it, as browsers keep saves by address.
#[derive(Debug)]
pub struct BindError {
    port: u16,
    reason: String,
}

impl fmt::Display for BindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cannot serve the game at port {}: {}\nIt is always at this port, since browsers keep \
             saves by address. Is the game running already?",
            self.port, self.reason
        )
    }
}

impl std::error::Error for BindError {}

struct Host {
    assets: PathBuf,
    address: String,
    site: RwLock<Site>,
    reload: Option<Box<Reload>>,
    on_error: Box<OnError>,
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
        if let Some(reload) = &self.reload
            && self.site().is_entry(request.url())
        {
            match reload() {
                Ok(site) => *self.site.write().unwrap_or_else(|e| e.into_inner()) = site,
                Err(e) => {
                    (self.on_error)(&e);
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
                (self.on_error)(&format!("cannot read {}: {e}", path.display()));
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
