//! Getting a token from a registry in the browser, where a person signs in and allows it.
//!
//! The browser brings a code to a port of this machine, for as long as scribe waits for it. The code
//! is no use to anyone else: exchanging it takes a secret that only this process has (PKCE).

use crate::Error;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rmod_api::{TokenExchange, TokenRequest};
use rmod_client::Client;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// How long to wait for the person, who may have to sign up first.
const PATIENCE: Duration = Duration::from_secs(15 * 60);

/// How long a connection may take to send its request: browsers open some that they do not use.
const REQUEST_TIME: Duration = Duration::from_secs(10);

/// Largest request read, in bytes.
const MAX_REQUEST_SIZE: u64 = 64 * 1024;

/// Longest name of this machine told to the registry, in characters. Names of tokens have 64.
const MAX_MACHINE_LEN: usize = 48;

/// Has the person allow a token of `server` with `permissions`, in the browser.
pub(crate) fn get_token(server: &str, permissions: &str) -> Result<String, Error> {
    let failed = |reason: String| Error::NoTokenFromBrowser { reason };
    let waiting = Waiting::start().map_err(|e| failed(format!("cannot listen for it: {e}")))?;
    let code_verifier = random();
    let request = TokenRequest {
        port: waiting.port,
        state: waiting.state.clone(),
        code_challenge: URL_SAFE_NO_PAD.encode(Sha256::digest(&code_verifier)),
        name: token_name(),
        permissions: permissions.to_owned(),
    };
    let client = Client::new(server);
    let url = client.token_request_url(&request);
    eprintln!(
        "Allow it in the browser. If none opens, open this address on this machine:\n\n  {url}\n"
    );
    eprintln!("To use a token made elsewhere instead, stop this and run `scribe login --paste`.");
    open(&url);
    let code = waiting.code(PATIENCE).map_err(failed)?;
    client
        .exchange_token(&TokenExchange {
            code,
            code_verifier,
        })
        .map_err(Error::Registry)
}

/// 32 random bytes in base64url, which addresses hold as it is.
fn random() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("the system random number generator is available");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// What to call the token: this program and, for the person to tell their tokens apart, this machine.
fn token_name() -> String {
    // Of this name on Windows, macOS and most Linux systems.
    let output = Command::new("hostname").stdin(Stdio::null()).output();
    let machine = output.ok().filter(|output| output.status.success());
    let machine = machine.and_then(|output| String::from_utf8(output.stdout).ok());
    match machine.as_deref().map(str::trim) {
        Some(machine) if !machine.is_empty() && !machine.contains(char::is_control) => {
            let machine: String = machine.chars().take(MAX_MACHINE_LEN).collect();
            format!("scribe on {machine}")
        }
        _ => "scribe".to_owned(),
    }
}

/// Listening for the browser to bring an answer.
struct Waiting {
    port: u16,
    /// What tells the answer from other requests, which any page in the browser can make.
    state: String,
    answers: Receiver<Answer>,
}

/// The code, or why there is none.
type Answer = Result<String, String>;

impl Waiting {
    fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let state = random();
        let (sender, answers) = channel();
        let expected = state.clone();
        // Ends with the process, which has nothing else to do for long.
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (sender, expected) = (sender.clone(), expected.clone());
                // Each on its own, so that one that sends nothing does not hold up the others.
                std::thread::spawn(move || serve(stream, &expected, &sender));
            }
        });
        Ok(Self {
            port,
            state,
            answers,
        })
    }

    fn code(&self, patience: Duration) -> Answer {
        match self.answers.recv_timeout(patience) {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => Err("it took too long".to_owned()),
            Err(RecvTimeoutError::Disconnected) => Err("cannot listen for it".to_owned()),
        }
    }
}

/// Answers a request, and sends what it brings if it has the `state` expected.
fn serve(stream: TcpStream, state: &str, answers: &Sender<Answer>) {
    let _ = stream.set_read_timeout(Some(REQUEST_TIME));
    let _ = stream.set_write_timeout(Some(REQUEST_TIME));
    let Some(target) = read_target(&stream) else {
        return;
    };
    let answer = read_answer(&target, state);
    let (status, text) = match &answer {
        Some(Ok(_)) => (
            "200 OK",
            "Done here. Go back to the terminal to see how it went.",
        ),
        Some(Err(_)) => ("200 OK", "Not allowed. You can close this page."),
        None => ("404 Not Found", "There is nothing here."),
    };
    // The address has the code, which is for no other page.
    let _ = write!(
        &stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
    if let Some(answer) = answer {
        let _ = answers.send(answer);
    }
}

/// The path and query of a `GET` request. The rest of it is read too, as closing a connection with
/// something unread can lose the response.
fn read_target(stream: &TcpStream) -> Option<String> {
    let mut lines = BufReader::new(stream.take(MAX_REQUEST_SIZE)).lines();
    let first = lines.next()?.ok()?;
    while !lines.next()?.ok()?.is_empty() {}
    let (target, _) = first.strip_prefix("GET ")?.split_once(' ')?;
    Some(target.to_owned())
}

/// What the browser brings at `target`, if it is the answer with `state`.
fn read_answer(target: &str, state: &str) -> Option<Answer> {
    let query = target.strip_prefix("/?")?;
    // Codes and states have nothing that is escaped in an address.
    let value = |name: &str| {
        let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
        pairs.find(|(key, _)| *key == name).map(|(_, value)| value)
    };
    if value("state") != Some(state) {
        return None;
    }
    match (value("code"), value("error")) {
        (Some(code), None) => Some(Ok(code.to_owned())),
        (None, Some(_)) => Some(Err("it was not allowed there".to_owned())),
        _ => None,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends a request for `target`, as a browser does, and returns the response.
    fn visit(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        write!(stream, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    #[test]
    fn waits_for_the_answer_to_its_own_request() {
        let waiting = Waiting::start().unwrap();
        let (port, state) = (waiting.port, &waiting.state);
        // A connection that the browser opened ahead, and sends nothing on.
        let _idle = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        for other in [
            "/favicon.ico".to_owned(),
            "/?code=stolen".to_owned(),
            "/?code=stolen&state=guess".to_owned(),
            format!("/?state={state}"),
            format!("/other?code=c&state={state}"),
        ] {
            let response = visit(port, &other);
            assert!(response.starts_with("HTTP/1.1 404 "), "{other}: {response}");
        }
        assert!(waiting.code(Duration::ZERO).is_err());

        let response = visit(port, &format!("/?code=c0de&state={state}"));
        assert!(response.starts_with("HTTP/1.1 200 "), "{response}");
        assert_eq!(waiting.code(REQUEST_TIME), Ok("c0de".to_owned()));
    }

    #[test]
    fn is_told_that_it_is_not_allowed() {
        let waiting = Waiting::start().unwrap();
        let state = &waiting.state;
        visit(
            waiting.port,
            &format!("/?error=access_denied&state={state}"),
        );
        let answer = waiting.code(REQUEST_TIME);
        assert!(answer.unwrap_err().contains("not allowed"));
    }

    #[test]
    fn names_fit() {
        let name = token_name();
        assert!(name.starts_with("scribe"), "{name}");
        assert!(name.chars().count() <= 64, "{name}");
    }
}
