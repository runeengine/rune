//! What a host of the runtime `html` promises the games it runs, which are web exports of game
//! engines: which file is at which address, and the headers it is sent with (see
//! `docs/design/web-exports.md`).
//!
//! There is no server here, and no file is read, so that all hosts answer the same: `rune run`, and
//! later the rpak launcher and sites.

mod headers;
mod range;
mod settings;
mod target;

pub use range::{Range, range};
pub use settings::Settings;

use semver::Version;
use std::collections::BTreeSet;
use std::fmt;

/// What the runtime is called in `[compat]` and `[runtime.<name>]`.
pub const RUNTIME_NAME: &str = "html";

/// The version of what is promised here, which `[compat]` asks for.
pub const VERSION: Version = Version::new(1, 0, 0);

/// A game, as a browser sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    settings: Settings,
    files: BTreeSet<String>,
}

/// What a browser asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request<'a> {
    pub method: &'a str,
    /// The path of the address and its query, as they are in the request.
    pub target: &'a str,
    /// Whether the request has the header `Service-Worker`, as that for the script of one does.
    pub service_worker: bool,
}

/// What to answer a [`Request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer<'a> {
    pub status: u16,
    pub headers: Vec<(&'static str, &'static str)>,
    /// The file to send, by its path in `assets`. For `HEAD`, only its size is sent.
    pub file: Option<&'a str>,
    /// Whether a part of the file can be asked for (see [`range`]).
    pub ranges: bool,
}

impl Site {
    /// The game whose `assets` has `files`, by their paths in it, joined with `/`.
    pub fn new(
        settings: Settings,
        files: impl IntoIterator<Item = String>,
    ) -> Result<Self, NoEntry> {
        let files: BTreeSet<_> = files.into_iter().collect();
        if !files.contains(&settings.entry) {
            return Err(NoEntry(settings.entry));
        }
        Ok(Self { settings, files })
    }

    /// The path of the address to open.
    pub fn entry(&self) -> String {
        target::from_path(&self.settings.entry)
    }

    /// Whether `target`, of a [`Request`], is the page to open.
    pub fn is_entry(&self, target: &str) -> bool {
        target::to_path(target).is_some_and(|path| path == self.settings.entry)
    }

    pub fn answer(&self, request: &Request) -> Answer<'_> {
        let mut headers = headers::of_all(&self.settings);
        let mut refuse = |status| Answer {
            status,
            headers: std::mem::take(&mut headers),
            file: None,
            ranges: false,
        };
        if !["GET", "HEAD"].contains(&request.method) {
            let mut answer = refuse(405);
            answer.headers.push(("Allow", "GET, HEAD"));
            return answer;
        }
        // One would go on answering with the files of an old version.
        if request.service_worker {
            return refuse(403);
        }
        let Some(file) = target::to_path(request.target).and_then(|path| self.files.get(&path))
        else {
            return refuse(404);
        };

        let (kind, encoding) = headers::of_file(file);
        headers.push(("Content-Type", kind));
        match encoding {
            Some(encoding) => headers.push(("Content-Encoding", encoding)),
            None => headers.push(("Accept-Ranges", "bytes")),
        }
        Answer {
            status: 200,
            headers,
            file: Some(file),
            ranges: encoding.is_none(),
        }
    }
}

/// The page to open, which this names, is not among the files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoEntry(pub String);

impl fmt::Display for NoEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the page to open, {:?}, is not in assets: put there what the engine exported, or name \
             the page with `entry` in [runtime.{RUNTIME_NAME}]",
            self.0
        )
    }
}

impl std::error::Error for NoEntry {}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(settings: Settings) -> Site {
        let files = [
            "index.html",
            "My Game.wasm",
            "Build/game.wasm.br",
            "game.js",
        ];
        Site::new(settings, files.map(String::from)).unwrap()
    }

    fn get(target: &str) -> Request<'_> {
        Request {
            method: "GET",
            target,
            service_worker: false,
        }
    }

    fn header<'a>(answer: &'a Answer, name: &str) -> Option<&'a str> {
        let mut found = answer.headers.iter().filter(|header| header.0 == name);
        let value = found.next().map(|header| header.1);
        assert_eq!(found.next(), None, "{name}");
        value
    }

    #[test]
    fn files_are_at_their_paths() {
        let site = site(Settings::default());
        for (target, file) in [
            ("/index.html", Some("index.html")),
            ("/game.js?v=1", Some("game.js")),
            ("/My%20Game.wasm", Some("My Game.wasm")),
            ("/Build/game.wasm.br", Some("Build/game.wasm.br")),
            ("/", None),
            ("/Build", None),
            ("/Build/", None),
            ("/build/game.wasm.br", None),
            ("//game.js", None),
            ("/Build/../game.js", None),
            ("/Build/%2e%2e/game.js", None),
            ("game.js", None),
            ("http://other/game.js", None),
        ] {
            let answer = site.answer(&get(target));
            assert_eq!(answer.file, file, "{target}");
            let status = if file.is_some() { 200 } else { 404 };
            assert_eq!(answer.status, status, "{target}");
        }
    }

    #[test]
    fn compressed_files_have_no_ranges() {
        let site = site(Settings::default());
        let answer = site.answer(&get("/Build/game.wasm.br"));
        assert_eq!(header(&answer, "Content-Type"), Some("application/wasm"));
        assert_eq!(header(&answer, "Content-Encoding"), Some("br"));
        assert_eq!(header(&answer, "Accept-Ranges"), None);
        assert!(!answer.ranges);
        let answer = site.answer(&get("/game.js"));
        assert_eq!(header(&answer, "Content-Encoding"), None);
        assert_eq!(header(&answer, "Accept-Ranges"), Some("bytes"));
        assert!(answer.ranges);
    }

    #[test]
    fn only_reading_is_allowed_and_no_service_worker() {
        let site = site(Settings::default());
        let answer = site.answer(&Request {
            method: "POST",
            ..get("/game.js")
        });
        assert_eq!((answer.status, answer.file), (405, None));
        assert_eq!(header(&answer, "Allow"), Some("GET, HEAD"));
        let answer = site.answer(&Request {
            method: "HEAD",
            ..get("/game.js")
        });
        assert_eq!((answer.status, answer.file), (200, Some("game.js")));
        let answer = site.answer(&Request {
            service_worker: true,
            ..get("/game.js")
        });
        assert_eq!((answer.status, answer.file), (403, None));
    }

    #[test]
    fn every_answer_has_the_headers_the_game_asks_for() {
        let plain = site(Settings::default());
        let asks = site(Settings {
            cross_origin_isolated: true,
            network: true,
            ..Settings::default()
        });
        for target in ["/index.html", "/game.js", "/missing"] {
            let answer = plain.answer(&get(target));
            assert_eq!(header(&answer, "Cross-Origin-Embedder-Policy"), None);
            let policy = header(&answer, "Content-Security-Policy").unwrap();
            assert!(!policy.contains("https:"), "{policy}");

            let answer = asks.answer(&get(target));
            assert_eq!(
                header(&answer, "Cross-Origin-Embedder-Policy"),
                Some("require-corp")
            );
            assert_eq!(
                header(&answer, "Cross-Origin-Opener-Policy"),
                Some("same-origin")
            );
            let policy = header(&answer, "Content-Security-Policy").unwrap();
            assert!(policy.contains("https: wss:"), "{policy}");
        }
    }

    #[test]
    fn the_entry_has_to_be_there() {
        let settings = Settings {
            entry: "web/My Game#1.html".to_owned(),
            ..Settings::default()
        };
        Site::new(settings.clone(), ["index.html".to_owned()]).unwrap_err();
        let site = Site::new(settings.clone(), [settings.entry]).unwrap();
        assert_eq!(site.entry(), "/web/My%20Game%231.html");
        assert!(site.is_entry(&site.entry()));
        assert!(!site.is_entry("/"));
    }
}
