//! Runs pages in the window. This takes an engine built by `cargo xtask html-engine`, whose directory is
//! in `RUNE_HTML_ENGINE`, a display (`xvfb-run` will do) and a user other than root.
#![cfg(target_os = "linux")]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

/// Long enough for a slow machine.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Serves `page` at every path, and tells the host and path of what is asked for. Returns the port.
fn serve(page: &'static str) -> (u16, Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sender, asked) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, sender) = (stream.unwrap(), sender.clone());
            std::thread::spawn(move || {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                // Chromium connects ahead of time too, and then asks for nothing.
                let Some(Ok(first)) = lines.next() else {
                    return;
                };
                let headers: Vec<_> = lines
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                let host = headers.iter().find_map(|line| line.strip_prefix("Host: "));
                let host = host.and_then(|host| host.split('.').next()).unwrap_or("");
                let path = first.split(' ').nth(1).unwrap();
                let _ = sender.send(format!("{host}{path}"));
                let size = page.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {size}\r\n\
                     Connection: close\r\n\r\n{page}"
                );
            });
        }
    });
    (port, asked)
}

fn wait_for(asked: &Receiver<String>, wanted: &str) {
    loop {
        let path = asked.recv_timeout(TIMEOUT);
        let path = path.unwrap_or_else(|_| panic!("the page never asked for {wanted}"));
        assert!(!path.starts_with("other"), "the page got to {path}");
        if path == wanted {
            return;
        }
    }
}

fn open(port: u16, store: &Path) -> Child {
    let engine = std::env::var_os("RUNE_HTML_ENGINE").expect("RUNE_HTML_ENGINE is not set");
    Command::new(Path::new(&engine).join("rune-html"))
        .args(["--url", &format!("http://game.localhost:{port}/")])
        .args(["--title", "A game", "--store"])
        .arg(store)
        .env("RUNE_HTML_SOFTWARE", "1")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap()
}

/// Closes the window as the end of `rune` does.
fn close(mut window: Child) {
    drop(window.stdin.take());
    assert!(window.wait().unwrap().success());
}

/// The processes that `parent` started, and those that they did.
fn descendants(parent: u32) -> Vec<u32> {
    let children = fs::read_to_string(format!("/proc/{parent}/task/{parent}/children"));
    let children = children.unwrap_or_default();
    let children = children.split_whitespace().map(|id| id.parse().unwrap());
    children
        .flat_map(|child| [vec![child], descendants(child)].concat())
        .collect()
}

/// Whether a process is in namespaces other than ours, and may only make some system calls.
fn is_sandboxed(process: u32) -> bool {
    let namespace = |process: &str| fs::read_link(format!("/proc/{process}/ns/user")).ok();
    let status = fs::read_to_string(format!("/proc/{process}/status")).unwrap_or_default();
    let theirs = namespace(&process.to_string());
    theirs.is_some() && theirs != namespace("self") && status.contains("\nSeccomp:\t2\n")
}

#[test]
#[ignore = "takes an engine and a display"]
fn a_game_has_a_sandbox_and_keeps_its_saves() {
    let store = tempfile::tempdir().unwrap();
    let (port, asked) = serve(
        "<script>localStorage.runs = (+localStorage.runs || 0) + 1;
         const gl = document.createElement('canvas').getContext('webgl2');
         fetch(`/run-${localStorage.runs}-${!!gl}-${isSecureContext}`)</script>",
    );
    for run in 1..=2 {
        let window = open(port, store.path());
        wait_for(&asked, &format!("game/run-{run}-true-true"));
        let processes = descendants(window.id());
        assert!(processes.into_iter().any(is_sandboxed));
        close(window);
    }
}

#[test]
#[ignore = "takes an engine and a display"]
fn a_game_stays_at_its_address() {
    let store = tempfile::tempdir().unwrap();
    let (port, asked) = serve(
        "<script>const other = `http://other.localhost:${location.port}/`;
         location = other;
         setTimeout(() => {
             const a = document.createElement('a');
             Object.assign(a, { href: other, target: '_blank' }).click();
             setTimeout(() => fetch('/still-here'), 1000);
         }, 1000)</script>",
    );
    let window = open(port, store.path());
    wait_for(&asked, "game/still-here");
    close(window);
}
