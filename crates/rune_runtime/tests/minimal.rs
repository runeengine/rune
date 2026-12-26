//! Running a project in minimal mode, without a window: its mods must still load and run.
//!
//! The mod list is written here, as a front would after resolving the project's mods: the
//! runtime finds no mods by itself.
//!
//! Minimal mode runs until it is stopped, so the test watches the runtime's output for the
//! mod's greeting and then kills it.

use rune_toolchain::{Launch, LaunchMod, ModList};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Printed by `minimal_mod` when it starts.
const GREETING: &str = "Hello from minimal_mod!";

/// How long the runtime may take to load the mod. Generous, for debug builds on slow CI.
const TIMEOUT: Duration = Duration::from_secs(120);

#[test]
fn minimal_mode_runs_mods() {
    let project_dir = std::path::absolute(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../rune/examples/minimal_run/projects/hello_world"),
    )
    .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let mods = temp.path().join("mods.toml");
    ModList {
        mods: vec![LaunchMod {
            id: "minimal_mod".into(),
            version: "0.1.0".parse().unwrap(),
            dir: project_dir.join("mods").join("minimal_mod"),
            entry: "minimal_mod.wasm".into(),
        }],
    }
    .write(&mods)
    .unwrap();
    let launch = Launch {
        project_dir,
        minimal: true,
        debug: false,
        args: Vec::new(),
        mods: Some(mods),
    };
    let mut child = Command::new(env!("CARGO_BIN_EXE_rune-rt"))
        .args(launch.args(1))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    // `Some(line)` for each line of stdout, then `None` once it closes, which happens when
    // the runtime exits.
    let (lines, received) = mpsc::channel();
    let stdout = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if lines.send(Some(line)).is_err() {
                return;
            }
        }
        let _ = lines.send(None);
    });
    let mut stderr = child.stderr.take().unwrap();
    let stderr = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });

    let mut stdout = Vec::new();
    let greeted = loop {
        match received.recv_timeout(TIMEOUT) {
            Ok(Some(line)) if line.contains(GREETING) => break true,
            Ok(Some(line)) => stdout.push(line),
            Ok(None) | Err(_) => break false,
        }
    };

    let _ = child.kill();
    let status = child.wait().unwrap();
    let stderr = stderr.join().unwrap();
    assert!(
        greeted,
        "the mod did not run (runtime {status})\nstdout:\n{}\nstderr:\n{stderr}",
        stdout.join("\n")
    );
}
