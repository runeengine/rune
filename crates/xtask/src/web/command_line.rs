//! `rune run --web`.

use super::browser::Browser;
use super::test::{Cached, DEMO_TEXT, open_message, runs, runs_with};
use super::{Result, demo, output, repository, same, www};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const DOWNLOADED: &str = "performance.getEntriesByType('resource')
    .filter((entry) => entry.name.endsWith('/runtime.js'))
    .map((entry) => [entry.transferSize, entry.decodedBodySize > 0])";

const KEPT: &str = "(async () => {
    const root = await navigator.storage.getDirectory();
    const rpaks = await (await root.getDirectoryHandle('rune')).getDirectoryHandle('rpaks');
    let count = 0;
    for await (const _ of rpaks.keys()) count += 1;
    return count;
})()";

/// Runs a copy of the demo, changes it and reloads the page. Then its rpak.
pub async fn works(browser: &Browser, version: &str) -> Result<()> {
    output(
        Command::new(env!("CARGO"))
            .args(["build", "--quiet", "--locked", "-p", "runeengine_cli"])
            .current_dir(repository()),
    )?;
    let dir = tempfile::Builder::new().prefix("rune-web-").tempdir()?;
    let home = dir.path().join("home");
    let toolchain = home.join("toolchains").join(version);
    copy_dir(
        &repository().join("target/debug/web"),
        &toolchain.join("web"),
    )?;
    fs::write(
        toolchain.join("toolchain.toml"),
        format!("version = \"{version}\"\ncontracts = [1]\nexecutable = \"rune-rt\"\n"),
    )?;
    let project = dir.path().join("project");
    copy_dir(&demo(), &project)?;
    // As natively, the toolchain that is named runs it whatever it asks for.
    let manifest = project.join("rune.toml");
    for path in [&manifest, &project.join("mods/spinner/rmod.toml")] {
        let toml = fs::read_to_string(path)?;
        let newer = toml.replace(r#"rune = ">=0.0.1""#, r#"rune = ">=9.0.1""#);
        same(
            "the demo asks for another version",
            &(newer == toml),
            &false,
        )?;
        fs::write(path, newer)?;
    }

    let rune = Rune::start(&project, &home, version)?;
    let (page, first) = runs(browser, &rune.address).await?;
    let none = Cached {
        files: false,
        mods: 0,
    };
    same("kept before the first run", &first.cached, &none)?;
    page.close().await?;

    fs::write(project.join("assets/note.txt"), "changed")?;
    let scene = project.join("scenes/main.toml");
    let toml = fs::read_to_string(&scene)?;
    fs::write(scene, toml.replace(DEMO_TEXT, "Changed"))?;
    let (page, second) = runs_with(browser, &rune.address, "changed", "Changed").await?;
    let downloaded: Vec<(u64, bool)> = page.evaluate(DOWNLOADED).await?;
    same(
        "the runtime as downloaded again",
        &downloaded,
        &vec![(0, true)],
    )?;
    let compiled = Cached {
        files: false,
        mods: 1,
    };
    same("kept before the second run", &second.cached, &compiled)?;
    same("rpaks kept", &page.evaluate::<u32>(KEPT).await?, &1)?;
    page.close().await?;

    fs::write(&manifest, "not a manifest")?;
    open_message(browser, &rune.address, r"500 .*(rune\.toml|TOML)").await?;

    // Another site that made its name lead here.
    let status = status(&rune.address, "example.com")?;
    same("the answer to another site", &status.as_str(), &"403")?;
    drop(rune);

    let rune = Rune::start(&www().join("hello_web.rpak"), &home, version)?;
    let (page, _) = runs(browser, &rune.address).await?;
    page.close().await
}

/// A running `rune run --web`, stopped when dropped.
struct Rune {
    process: Child,
    /// The one it says to open.
    address: String,
}

impl Rune {
    fn start(path: &Path, home: &Path, version: &str) -> Result<Self> {
        let mut command = Command::new(repository().join("target/debug/rune"));
        command
            .arg(format!("+{version}"))
            .args(["run", "--web", "--offline", "--no-build"])
            .arg(path)
            .env("RUNE_HOME", home)
            .env("RUNE_WEB_OPEN", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        // A process group, which Ctrl+C would end as a whole.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut process = command.spawn()?;
        let stdout = process.stdout.take().ok_or("no stdout")?;
        let mut rune = Self {
            process,
            address: String::new(),
        };
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            // Read to the end, so that it never waits for someone to.
            for line in BufReader::new(stdout).lines().map_while(|line| line.ok()) {
                let _ = sender.send(line);
            }
        });
        while rune.address.is_empty() {
            let line = lines
                .recv_timeout(Duration::from_secs(30))
                .map_err(|_| "`rune run --web` did not say its address")?;
            if let Some(address) = line.strip_prefix("Open ") {
                rune.address = address.to_owned();
            }
        }
        Ok(rune)
    }
}

impl Drop for Rune {
    fn drop(&mut self) {
        let id = self.process.id();
        // With the server it started.
        let mut stop = if cfg!(windows) {
            let mut command = Command::new("taskkill");
            command.args(["/T", "/F", "/PID", &id.to_string()]);
            command
        } else {
            let mut command = Command::new("sh");
            command.args(["-c", &format!("kill -s TERM -- -{id}")]);
            command
        };
        if let Err(e) = output(&mut stop) {
            eprintln!("warning: {e}");
            let _ = self.process.kill();
        }
        let _ = self.process.wait();
    }
}

/// The status of the answer to a request for the project that names another `host`.
fn status(address: &str, host: &str) -> Result<String> {
    let rest = address.strip_prefix("http://").ok_or("not http")?;
    let mut stream = TcpStream::connect(rest.split('/').next().unwrap_or_default())?;
    write!(
        stream,
        "GET /project.rpak HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    Ok(answer.split(' ').nth(1).unwrap_or_default().to_owned())
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}
