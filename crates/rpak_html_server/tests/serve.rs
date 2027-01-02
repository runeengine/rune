//! What a host of the server can set. `rune_cli` has the tests of what a browser gets.

use rpak_html_server::{Address, Server};
use rpak_site::{Settings, Site};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::mpsc;

fn site(files: &[&str]) -> Result<Site, String> {
    let settings = Settings::from_manifest("").map_err(|e| e.to_string())?;
    Site::new(settings, files.iter().map(|file| (*file).to_owned())).map_err(|e| e.to_string())
}

/// A game of its own for each test, as they run at the same time.
fn address(port: u8) -> Address {
    let mut hash = [0; 32];
    hash[17] = port;
    Address::of(&hash)
}

fn bind(address: &Address, assets: &Path) -> Server {
    let site = site(&["index.html", "missing.js"]).unwrap();
    Server::bind(address, assets.to_owned(), site).unwrap()
}

fn get(address: &Address, target: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", address.port())).unwrap();
    let host = address.host();
    write!(
        stream,
        "GET {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn the_host_hears_what_went_wrong() {
    let assets = tempfile::tempdir().unwrap();
    std::fs::write(assets.path().join("index.html"), "<p>game</p>").unwrap();
    let address = address(1);
    let (sender, errors) = mpsc::channel();
    let server =
        bind(&address, assets.path()).on_error(move |e| sender.send(e.to_owned()).unwrap());
    assert_eq!(
        server.url(),
        format!("http://{}/index.html", address.host())
    );
    std::thread::spawn(|| server.run());

    assert!(get(&address, "/index.html").ends_with("<p>game</p>"));
    assert!(errors.try_recv().is_err());
    assert!(get(&address, "/missing.js").starts_with("HTTP/1.1 500"));
    assert!(errors.recv().unwrap().contains("missing.js"));
}

#[test]
fn only_the_page_loads_the_game_again() {
    let assets = tempfile::tempdir().unwrap();
    std::fs::write(assets.path().join("index.html"), "<p>game</p>").unwrap();
    std::fs::write(assets.path().join("new.js"), "new").unwrap();
    let address = address(2);
    let server = bind(&address, assets.path()).reload_with(|| site(&["index.html", "new.js"]));
    std::thread::spawn(|| server.run());

    assert!(get(&address, "/new.js").starts_with("HTTP/1.1 404"));
    assert!(get(&address, "/index.html").starts_with("HTTP/1.1 200"));
    assert!(get(&address, "/new.js").starts_with("HTTP/1.1 200"));
}

#[test]
fn a_game_has_no_other_address() {
    let assets = tempfile::tempdir().unwrap();
    let address = address(3);
    let _running = bind(&address, assets.path());
    let again = Server::bind(
        &address,
        assets.path().to_owned(),
        site(&["index.html"]).unwrap(),
    );
    let Err(error) = again else {
        panic!("it took the same address twice");
    };
    assert!(error.to_string().contains(&address.port().to_string()));
}
