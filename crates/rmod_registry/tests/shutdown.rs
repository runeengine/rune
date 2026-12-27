//! Stopping the server with the signals service managers and container runtimes send.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(30);

/// Kills the server if the test fails before it stops.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for<T>(what: &str, mut poll: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = poll() {
            return value;
        }
        assert!(start.elapsed() < TIMEOUT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Stops the server with `signal` during a request, which must still be answered.
fn stops_gracefully(signal: &str) {
    let storage = tempfile::tempdir().unwrap();
    let mut server = Server(
        Command::new(env!("CARGO_BIN_EXE_rmod_registry"))
            // Any free port: one chosen here could be taken by another test before the
            // server listens on it.
            .args(["serve", "--db", "mem://", "--listen", "127.0.0.1:0"])
            .arg("--storage")
            .arg(storage.path())
            .env("RUST_LOG", "info,surrealdb=warn")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    // Kept open until the server stops, since it goes on logging.
    let mut log = BufReader::new(server.0.stderr.take().unwrap()).lines();
    let address: SocketAddr = log
        .find_map(|line| {
            let line = line.unwrap();
            let (_, address) = line.split_once("serving the rmod registry on http://")?;
            Some(address.parse().unwrap())
        })
        .expect("the server starts");
    let mut request = TcpStream::connect(address).unwrap();
    request.set_read_timeout(Some(TIMEOUT)).unwrap();

    // An upload whose body is only half sent. The server asks for the body once it is
    // handling the request.
    write!(
        request,
        "PUT /api/v1/mods HTTP/1.1\r\nHost: {address}\r\nContent-Length: 8\r\n\
         Expect: 100-continue\r\n\r\n"
    )
    .unwrap();
    let mut interim = [0; 25];
    request.read_exact(&mut interim).unwrap();
    assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
    request.write_all(b"half").unwrap();

    let killed = Command::new("kill")
        .args(["-s", signal, &server.0.id().to_string()])
        .status()
        .unwrap();
    assert!(killed.success());
    wait_for("the server to refuse connections", || {
        TcpStream::connect(address).err()
    });
    assert!(server.0.try_wait().unwrap().is_none(), "stopped too early");

    request.write_all(b"half").unwrap();
    let mut response = String::new();
    request.read_to_string(&mut response).unwrap();
    // Answered, though refused: the request has no token.
    assert!(response.starts_with("HTTP/1.1 401"), "{response}");
    let status = wait_for("the server to stop", || server.0.try_wait().unwrap());
    assert!(status.success(), "{status}");
}

#[test]
fn sigterm() {
    stops_gracefully("TERM");
}

#[test]
fn sigint() {
    stops_gracefully("INT");
}
