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
    runs(project_dir, module, None, "Hello from minimal_mod!");
}

#[test]
fn mods_get_their_configs() {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("spinner.json");
    std::fs::write(&config, r#"{"speed":0.5}"#).unwrap();
    let module = LaunchMod {
        name: Some("spinner".into()),
        config: Some(config),
        ..spinner()
    };
    runs(
        example("projects/hello_web"),
        module,
        None,
        "It turns by 0.5",
    );
}

#[test]
fn mods_find_what_a_scene_places() {
    let temp = tempfile::tempdir().unwrap();
    let scenes = temp.path().join("scenes.json");
    let json = r#"{ "main": [
        { "rune": { "camera": {}, "sprite": { "image": "mark.png" } } },
        { "components": { "rune:component/spinner/text": { "text": "Hello from a test" } } }
    ] }"#;
    std::fs::write(&scenes, json).unwrap();
    let project_dir = example("projects/hello_web");
    let greeting = "It shows: Hello from a test";
    runs(project_dir, spinner(), Some(scenes), greeting);
}

/// The mod of `hello_web`, without a config.
fn spinner() -> LaunchMod {
    LaunchMod {
        // Not what the mod calls itself, by which it finds its config.
        id: "text".into(),
        name: None,
        version: "0.1.0".parse().unwrap(),
        dir: example("projects/hello_web/mods/spinner"),
        entry: "spinner.wasm".into(),
        config: None,
    }
}

/// The absolute path of `path` in `examples`.
fn example(path: &str) -> PathBuf {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    std::path::absolute(examples.join(path)).unwrap()
}

/// Runs the project in `project_dir` with `module`, and the scenes in the file `scenes`, until that prints a line with `greeting`.
fn runs(project_dir: PathBuf, module: LaunchMod, scenes: Option<PathBuf>, greeting: &str) {
    let temp = tempfile::tempdir().unwrap();
    let mods = temp.path().join("mods.toml");
    let list = ModList {
        scenes,
        mods: vec![module],
    };
    list.write(&mods).unwrap();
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
