//! Running a project in minimal mode, without a window: its mods must still load and run.
//!
//! The mod list is written here, as a front would after resolving the project's mods: the
//! runtime finds no mods by itself. The mods have to be built first (see `examples/README.md`).
//!
//! Minimal mode runs until it is stopped, so the test watches the runtime's output for the
//! mod's greeting and then kills it.

use rune_toolchain::{Launch, LaunchMod, ModList};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// How long the runtime may take to load the mod. Generous, for debug builds on slow CI.
const TIMEOUT: Duration = Duration::from_secs(120);

#[test]
fn minimal_mode_runs_mods() {
    let project_dir = example("projects/hello_world");
    let module = LaunchMod {
        id: "minimal_mod".into(),
        name: None,
        version: "0.1.0".parse().unwrap(),
        dir: example("mods/minimal_mod"),
        entry: "minimal_mod.wasm".into(),
        config: None,
    };
    runs(project_dir, module, "Hello from minimal_mod!");
}

#[test]
fn mods_get_their_configs() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("spinner.json");
    std::fs::write(&config, r#"{"text":"Hello from a test"}"#).unwrap();
    let project_dir = example("projects/hello_web");
    let module = LaunchMod {
        // Not what the mod calls itself, by which it finds its config.
        id: "text".into(),
        name: Some("spinner".into()),
        version: "0.1.0".parse().unwrap(),
        dir: project_dir.join("mods/spinner"),
        entry: "spinner.wasm".into(),
        config: Some(config),
    };
    runs(project_dir, module, "It shows: Hello from a test");
}

/// The absolute path of `path` in `examples`.
fn example(path: &str) -> PathBuf {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    std::path::absolute(examples.join(path)).unwrap()
}

/// Runs the project in `project_dir` with `module` until that prints a line with `greeting`.
fn runs(project_dir: PathBuf, module: LaunchMod, greeting: &str) {
    let temp = tempfile::tempdir().unwrap();
    let mods = temp.path().join("mods.toml");
    ModList { mods: vec![module] }.write(&mods).unwrap();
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
            Ok(Some(line)) if line.contains(greeting) => break true,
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
