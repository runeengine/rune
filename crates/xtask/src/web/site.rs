//! Serves the page as a site would: a file is sent compressed if there is a `.br` of it.

use super::Result;
use std::fs;
use std::net::Ipv4Addr;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use tiny_http::{Header, Request, Response, Server};

pub struct Site {
    /// On `localhost`, where browsers have OPFS without HTTPS.
    pub url: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Site {
    /// Serves the directory `root` until the process ends, at `port`, or any that is free if 0.
    pub fn serve(root: &Path, port: u16) -> Result<Self> {
        if !root.join("index.html").is_file() {
            let root = root.display();
            return Err(
                format!("no page in {root}: build it with `cargo xtask-web bundle`").into(),
            );
        }
        let server = Server::http((Ipv4Addr::LOCALHOST, port)).map_err(|e| e.to_string())?;
        let port = server.server_addr().to_ip().ok_or("no port")?.port();
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let (root, log) = (root.to_owned(), asked.clone());
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                let path = request.url().split('?').next().unwrap_or_default();
                log.lock().unwrap().push(path.to_owned());
                // A page that goes away before it has everything is no reason to stop.
                let _ = respond(request, &root);
            }
        });
        Ok(Self {
            url: format!("http://localhost:{port}/"),
            asked,
        })
    }

    /// The paths browsers asked for since the last call.
    pub fn take_asked(&self) -> Vec<String> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }
}

fn respond(request: Request, root: &Path) -> std::io::Result<()> {
    let path = request.url().split('?').next().unwrap_or_default();
    let mut file = PathBuf::from(path.trim_start_matches('/'));
    if path.ends_with('/') {
        file.push("index.html");
    }
    // Nothing that leads out of the root.
    let inside = file.components().all(|c| matches!(c, Component::Normal(_)));
    let file = root.join(file);
    if !inside || !file.is_file() {
        return request.respond(Response::empty(404));
    }
    let kind = match file.extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html",
        Some("js") => "text/javascript",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    };
    // The directories in `pkg` are named by their contents; the rest is asked for every time.
    let kept = path.strip_prefix("/pkg/").is_some_and(|p| p.contains('/'));
    let cache = if kept {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let accepts_brotli = request.headers().iter().any(|h| {
        h.field.equiv("Accept-Encoding") && h.value.as_str().split(", ").any(|v| v == "br")
    });
    let mut compressed = file.clone().into_os_string();
    compressed.push(".br");
    let compressed = accepts_brotli.then(|| fs::read(compressed).ok()).flatten();
    let mut headers = vec![
        header("Content-Type", kind),
        header("Cache-Control", cache),
        header("Vary", "Accept-Encoding"),
    ];
    if compressed.is_some() {
        headers.push(header("Content-Encoding", "br"));
    }
    let data = compressed.map_or_else(|| fs::read(&file), Ok)?;
    let mut response = Response::from_data(data);
    for header in headers {
        response.add_header(header);
    }
    request.respond(response)
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("the headers here are ASCII")
}
