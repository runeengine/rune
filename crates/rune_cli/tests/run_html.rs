//! `rune run` for a web export of another engine, asked over HTTP as a browser does.

use std::fs;
use std::io::{BufRead, BufReader, Lines, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard};

const MANIFEST: &str =
    "[project]\nname = \"game\"\nversion = \"0.1.0\"\n\n[compat]\nhtml = \"1\"\n";

/// A project with `manifest` and a few assets.
fn project(manifest: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("rune.toml"), manifest).unwrap();
    let assets = dir.path().join("assets");
    fs::create_dir(&assets).unwrap();
    fs::write(assets.join("index.html"), "<p>game</p>").unwrap();
    fs::write(assets.join("song.ogg"), "0123456789").unwrap();
    fs::write(assets.join("big.wasm"), vec![7; 100_000]).unwrap();
    fs::write(assets.join(".env"), "secret").unwrap();
    dir
}

fn rune(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rune"));
    command
        .env("RUNE_HOME", dir.join("home"))
        .env("RUNE_WEB_OPEN", "0")
        .env_remove("RUNE_HTML_ENGINE");
    command
}

/// Held by the [`Game`] that is running: two of them could happen to have the same port.
static RUNNING: Mutex<()> = Mutex::new(());

/// A game that is running.
struct Game {
    process: Child,
    /// Kept open, as the game writes to it.
    _stdout: Lines<BufReader<ChildStdout>>,
    _running: MutexGuard<'static, ()>,
    /// The name and port it is at.
    host: String,
}

impl Drop for Game {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn start(dir: &Path) -> Game {
    start_path(dir, dir)
}

/// Runs the project or rpak at `path`, with the Rune home in `dir`.
fn start_path(dir: &Path, path: &Path) -> Game {
    start_with(dir, |command| {
        command.arg("run").arg(path);
    })
}

/// Runs what `args` adds to the command, with the Rune home in `dir`.
fn start_with(dir: &Path, args: impl FnOnce(&mut Command)) -> Game {
    let running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    let mut command = rune(dir);
    args(&mut command);
    let mut process = command.stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(process.stdout.take().unwrap()).lines();
    let url = lines
        .by_ref()
        .map(Result::unwrap)
        .find_map(|line| line.strip_prefix("Open http://").map(str::to_owned))
        .expect("it says where the game is");
    let host = url.strip_suffix("/index.html").unwrap().to_owned();
    Game {
        process,
        _stdout: lines,
        _running: running,
        host,
    }
}

impl Game {
    /// The head, in lower case, and the body of the answer to `request`, a method and a target, with
    /// `headers`.
    fn ask(&self, request: &str, host: &str, headers: &str) -> (String, Vec<u8>) {
        let port = self.host.rsplit(':').next().unwrap().parse().unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "{request} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{headers}\r\n"
        )
        .unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let end = answer.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8(answer[..end].to_vec()).unwrap();
        (head.to_lowercase(), answer[end + 4..].to_vec())
    }

    fn get(&self, target: &str) -> (String, Vec<u8>) {
        self.ask(&format!("GET {target}"), &self.host, "")
    }
}

#[test]
fn serves_the_assets() {
    let dir = project(MANIFEST);
    let game = start(dir.path());

    let (head, body) = game.get("/index.html");
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert!(head.contains("content-type: text/html"), "{head}");
    assert!(head.contains("content-security-policy: "), "{head}");
    assert_eq!(body, b"<p>game</p>");

    // The size of large files is known too.
    let (head, body) = game.get("/big.wasm?v=1");
    assert!(head.contains("content-length: 100000"), "{head}");
    assert_eq!(body, vec![7; 100_000]);
    let (head, body) = game.ask("HEAD /big.wasm", &game.host, "");
    assert!(head.contains("content-length: 100000"), "{head}");
    assert!(body.is_empty());

    for target in [
        "/",
        "/missing",
        "/.env",
        "/../rune.toml",
        "/%2e%2e/rune.toml",
    ] {
        let (head, _) = game.get(target);
        assert!(head.starts_with("http/1.1 404"), "{target}: {head}");
    }
}

#[test]
fn sends_parts_of_files() {
    let dir = project(MANIFEST);
    let game = start(dir.path());
    let part = |range: &str| {
        game.ask(
            "GET /song.ogg",
            &game.host,
            &format!("Range: bytes={range}\r\n"),
        )
    };
    let (head, body) = part("2-4");
    assert!(head.starts_with("http/1.1 206"), "{head}");
    assert!(head.contains("content-range: bytes 2-4/10"), "{head}");
    assert_eq!(body, b"234");
    let (head, body) = part("10-");
    assert!(head.starts_with("http/1.1 416"), "{head}");
    assert!(head.contains("content-range: bytes */10"), "{head}");
    assert!(body.is_empty());
}

#[test]
fn only_its_own_page_gets_files() {
    let dir = project(MANIFEST);
    let game = start(dir.path());
    let port = game.host.rsplit(':').next().unwrap();
    for host in ["example.com", &format!("localhost:{port}")] {
        let (head, body) = game.ask("GET /index.html", host, "");
        assert!(head.starts_with("http/1.1 403"), "{host}: {head}");
        assert!(body.is_empty());
    }
    let (head, _) = game.ask("GET /big.wasm", &game.host, "Service-Worker: script\r\n");
    assert!(head.starts_with("http/1.1 403"), "{head}");
}

#[test]
fn reloading_the_page_shows_what_changed() {
    let dir = project(MANIFEST);
    let game = start(dir.path());
    fs::write(dir.path().join("assets/new.js"), "1").unwrap();
    assert!(game.get("/new.js").0.starts_with("http/1.1 404"));
    game.get("/index.html");
    assert!(game.get("/new.js").0.starts_with("http/1.1 200"));

    fs::remove_file(dir.path().join("assets/index.html")).unwrap();
    let (head, body) = game.get("/index.html");
    assert!(head.starts_with("http/1.1 500"), "{head}");
    assert!(String::from_utf8(body).unwrap().contains("not in assets"));
}

#[test]
fn a_game_is_always_at_the_same_address() {
    let dir = project(MANIFEST);
    let game = start(dir.path());
    // Not at another one if that is taken.
    let output = run(dir.path(), &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains("running already"), "{stderr}");

    let host = game.host.clone();
    drop(game);
    assert_eq!(start(dir.path()).host, host);
}

/// Runs a project that is refused.
fn run(dir: &Path, args: &[&str]) -> Output {
    rune(dir).arg("run").arg(dir).args(args).output().unwrap()
}

#[test]
fn what_cannot_be_run_is_refused() {
    let of = |manifest: &str, args: &[&str]| {
        let output = run(project(manifest).path(), args);
        assert!(!output.status.success());
        String::from_utf8(output.stderr).unwrap()
    };
    for (manifest, args, expected) in [
        (MANIFEST.replace("\"1\"", "\"1.1\""), &[][..], "has 1.0.0"),
        (
            format!("{MANIFEST}[mods]\na = \"1\"\n"),
            &[],
            "cannot have mods",
        ),
        (
            format!("{MANIFEST}[runtime.html]\nentry = \"a.html\"\n"),
            &[],
            "\"a.html\", is not in assets",
        ),
        (MANIFEST.to_owned(), &["--minimal"], "with --minimal"),
        (MANIFEST.to_owned(), &["--", "a"], "with arguments"),
        // For Rune, which there is no toolchain of here.
        (
            format!("{MANIFEST}rune = \"0.0.3\"\n"),
            &["--offline"],
            "0.0.3",
        ),
    ] {
        let error = of(&manifest, args);
        assert!(error.contains(expected), "{expected}: {error}");
    }
}

/// Packs the project in `dir` into `name` there.
fn pack(dir: &Path, name: &str) -> Output {
    rune(dir)
        .arg("pack")
        .arg(dir)
        .arg("--output")
        .arg(dir.join(name))
        .output()
        .unwrap()
}

#[test]
fn an_rpak_is_packed_and_run() {
    let dir = project(MANIFEST);
    let dir = dir.path();
    fs::write(dir.join(".rpakignore"), "!/assets/.env\nsong.ogg\n").unwrap();
    let output = pack(dir, "a.rpak");
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");

    let game = start_path(dir, &dir.join("a.rpak"));
    assert_eq!(game.get("/index.html").1, b"<p>game</p>");
    // All that was packed is there, and nothing else.
    assert_eq!(game.get("/.env").1, b"secret");
    assert!(game.get("/song.ogg").0.starts_with("http/1.1 404"));
    let host = game.host.clone();
    drop(game);

    // The same file, wherever it is, has the same saves, which are not those of the directory.
    fs::rename(dir.join("a.rpak"), dir.join("b.rpak")).unwrap();
    let game = start_path(dir, &dir.join("b.rpak"));
    assert_eq!(game.host, host);
    drop(game);
    assert_ne!(start(dir).host, host);
}

#[test]
fn another_file_of_the_name_is_not_run_without_asking() {
    let dir = project(MANIFEST);
    let dir = dir.path();
    assert!(pack(dir, "a.rpak").status.success());
    fs::write(dir.join("assets/index.html"), "other").unwrap();
    assert!(pack(dir, "b.rpak").status.success());

    let first = start_path(dir, &dir.join("a.rpak")).host.clone();
    let output = rune(dir)
        .arg("run")
        .arg(dir.join("b.rpak"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains("no terminal to ask in"), "{stderr}");
    assert_eq!(start_path(dir, &dir.join("a.rpak")).host, first);
}

#[test]
fn what_could_not_be_run_is_not_packed() {
    for (table, expected) in [
        ("[mods]\na = \"1\"", "cannot have mods"),
        ("[runtime.html]\nentry = \"a.html\"", "is not in assets"),
        (
            "[runtime.html]\nentry = \"song.ogg\"",
            "is not an .html file",
        ),
        ("[runtime.html]\nnetwrok = true", "`netwrok`"),
    ] {
        let dir = project(&format!("{MANIFEST}{table}\n"));
        let output = pack(dir.path(), "a.rpak");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{table}");
        assert!(stderr.contains(expected), "{expected}: {stderr}");
        assert!(!dir.path().join("a.rpak").exists());
    }
}

#[test]
fn inspecting_says_whether_a_game_goes_online() {
    for (table, expected) in [("", "no"), ("[runtime.html]\nnetwork = true\n", "yes")] {
        let dir = project(&format!("{MANIFEST}{table}"));
        assert!(pack(dir.path(), "a.rpak").status.success());
        let output = rune(dir.path())
            .args(["rpak", "inspect"])
            .arg(dir.path().join("a.rpak"))
            .output()
            .unwrap();
        let shown = String::from_utf8(output.stdout).unwrap();
        let lines = format!("\nhtml:    ^1\nonline:  {expected}\n");
        assert!(shown.contains(&lines), "{shown}");
        assert!(!shown.contains("\nrune:"), "{shown}");
    }
}

/// An engine whose window does what `script` says, in a directory of its own.
#[cfg(unix)]
fn engine(script: &str) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("rune-html");
    fs::write(&exe, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

#[cfg(unix)]
#[test]
fn an_engine_shows_the_game_until_its_window_is_closed() {
    let _running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    let manifest = MANIFEST.replace("version", "title = \"My Game\"\nversion");
    let project = project(&manifest);
    let dir = project.path();
    let run = |engine: &Path, path: &Path| {
        let mut command = rune(dir);
        command.env("RUNE_HTML_ENGINE", engine).arg("run").arg(path);
        command.output().unwrap()
    };

    let prints = engine(r#"printf '%s\n' "$@""#);
    let output = run(prints.path(), dir);
    assert!(output.status.success());
    let printed = String::from_utf8(output.stdout).unwrap();
    let args: Vec<_> = printed
        .lines()
        .skip_while(|line| *line != "--url")
        .collect();
    let [_, url, "--title", "My Game", "--store", store, "--author"] = args[..] else {
        panic!("{printed}");
    };
    let id = url
        .strip_prefix("http://")
        .unwrap()
        .split('.')
        .next()
        .unwrap();
    assert_eq!(Path::new(store), dir.join("home/html").join(id));

    // Whoever plays it has no use for the tools of whoever makes it.
    assert!(pack(dir, "game.rpak").status.success());
    let output = run(prints.path(), &dir.join("game.rpak"));
    let printed = String::from_utf8(output.stdout).unwrap();
    assert!(printed.contains("My Game"), "{printed}");
    assert!(!printed.contains("--author"), "{printed}");

    let fails = engine("exit 3");
    let output = run(fails.path(), dir);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("exit status: 3"));

    let output = run(&dir.join("nowhere"), dir);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("RUNE_HTML_ENGINE"));
}

#[test]
fn a_game_can_be_opened_in_the_browser_in_spite_of_an_engine() {
    let project = project(MANIFEST);
    let dir = project.path();
    let game = start_with(dir, |command| {
        command
            .env("RUNE_HTML_ENGINE", "nowhere")
            .args(["run", "--web"]);
        command.arg(dir);
    });
    assert!(game.get("/index.html").0.starts_with("http/1.1 200"));
}
