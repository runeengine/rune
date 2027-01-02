//! Running a project in minimal mode, without a window: its mods must still load and run.
//!
//! The mod list is written here, as a front would after resolving the project's mods: the
//! runtime finds no mods by itself. The mods have to be built first (see `examples/README.md`).
//!
//! Minimal mode runs until it is stopped, so the test watches the runtime's output for the
//! mod's greeting and then kills it.

use rune_toolchain::{EXIT_FAILURE, Launch, LaunchMod, ModList};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long the runtime may take to load the mod. Generous, for debug builds on slow CI.
const TIMEOUT: Duration = Duration::from_secs(120);

#[test]
fn minimal_mode_runs_mods() {
    let project_dir = example("projects/hello_world");
    let module = LaunchMod {
        id: "minimal_mod".into(),
        version: "0.1.0".parse().unwrap(),
        dir: example("mods/minimal_mod"),
        entry: "minimal_mod.wasm".into(),
        config: None,
    };
    runs(project_dir, vec![module], None, "Hello from minimal_mod!");
}

/// Two of the same mod, which would say the same if one got what is for the other.
#[test]
fn mods_get_their_configs() {
    let temp = tempfile::tempdir().unwrap();
    let module = |id: &str, speed: f32| {
        let config = temp.path().join(format!("{id}.json"));
        std::fs::write(&config, format!(r#"{{"speed":{speed}}}"#)).unwrap();
        LaunchMod {
            id: id.into(),
            config: Some(config),
            ..spinner()
        }
    };
    for greeting in ["It turns by 0.5", "It turns by 0.25"] {
        runs(
            example("projects/hello_web"),
            vec![module("slow", 0.25), module("fast", 0.5)],
            None,
            greeting,
        );
    }
}

#[test]
fn mods_find_what_a_scene_places() {
    let temp = tempfile::tempdir().unwrap();
    let scenes = temp.path().join("scenes.json");
    let json = r#"{ "main": [
        { "scene": "inner", "rune": { "camera": {} } }
    ], "inner": [
        { "components": { "rmod:component/spinner/text": { "text": "Hello from a test" } } }
    ] }"#;
    std::fs::write(&scenes, json).unwrap();
    let project_dir = example("projects/hello_web");
    let greeting = "It shows: Hello from a test";
    runs(project_dir, vec![spinner()], Some(scenes), greeting);
}

#[test]
fn a_signal_reaches_what_the_scene_joins_it_to() {
    let temp = tempfile::tempdir().unwrap();
    let scenes = temp.path().join("scenes.json");
    let json = r#"{ "main": [
        {
            "components": { "rmod:component/spinner/text": { "speed": 20 } },
            "on": { "rmod:signal/spinner/text/turned": [
                { "to": 1, "do": "rmod:action/spinner/text/reverse" }
            ] }
        },
        { "components": { "rmod:component/spinner/text": { "speed": 0 } } }
    ] }"#;
    std::fs::write(&scenes, json).unwrap();
    let project_dir = example("projects/hello_web");
    let reversed = "A text turns the other way";
    runs(project_dir, vec![spinner()], Some(scenes), reversed);
}

#[test]
fn mods_go_from_one_scene_to_the_next() {
    let temp = tempfile::tempdir().unwrap();
    let scenes = temp.path().join("scenes.json");
    let json = r#"{
        "one": [{
            "components": { "rmod:component/bench/placed": "first" },
            "on": { "rmod:signal/bench/placed/shown": [{ "do": "rmod:action/bench/next" }] }
        }],
        "two": [{ "components": { "rmod:component/bench/placed": "second" } }]
    }"#;
    std::fs::write(&scenes, json).unwrap();
    let project_dir = example("projects/hello_world");
    let said = runs(
        project_dir,
        vec![bench("scene")],
        Some(scenes),
        "scene: second",
    );
    // The mod is told a frame after its signal.
    assert_eq!(said, ["scene: first", "scene: first"]);
}

/// As `interface_works` in `crates/xtask/src/web/test.rs`, in a browser.
#[test]
fn mods_use_the_interface() {
    let project = tempfile::tempdir().unwrap();
    let manifest = "[project]\nname = \"a\"\nversion = \"0.1.0\"\n";
    std::fs::write(project.path().join("rune.toml"), manifest).unwrap();
    let data = project.path().join("assets/data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("hello.txt"), "Hello from a file").unwrap();
    let said = runs(
        project.path().to_owned(),
        vec![bench("interface")],
        None,
        "interface: removed",
    );
    let expected = [
        "interface: changed",
        "interface: found 2",
        "interface: hit 1",
        "interface: hit 2",
        "interface: hurt 2",
        "interface: counted 3",
    ];
    assert_eq!(said, expected);
}

/// As `std_works` in `crates/xtask/src/web/test.rs`, in a browser.
#[test]
fn mods_use_the_standard_library() {
    let project_dir = example("projects/hello_world");
    // Written without the end of a line, just before it exits.
    let said = runs(project_dir, vec![bench("std")], None, "std: exits");
    let expected = [
        "std: in parts, \u{3042}",
        "std: args 0",
        "std: vars 0",
        "std: stdin Some(0)",
        "std: terminal false",
        "std: after 2026 true",
        "std: slept true",
        "std: map 2",
        "std: read true",
        "std: write true",
        "std: list true",
        "std: tcp true",
        "std: udp true",
        "std: lookup true",
    ];
    assert_eq!(said, expected);
}

#[test]
fn images_end_it_with_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let file = |name: &str, json: &str| {
        let path = temp.path().join(name);
        std::fs::write(&path, json).unwrap();
        path
    };
    let scene = r#"{
        "main": [{ "scene": "inner" }],
        "inner": [{ "rune": { "sprite": { "image": "mark.png" } } }]
    }"#;
    let of_scene = ModList {
        scenes: Some(file("scenes.json", scene)),
        mods: Vec::new(),
    };
    // Which is only known once the mod runs.
    let of_mod = ModList {
        scenes: None,
        mods: vec![LaunchMod {
            config: Some(file("config.json", r#"{ "image": "mark.png" }"#)),
            ..spinner()
        }],
    };
    let loaded_by_mod = ModList {
        scenes: None,
        mods: vec![bench("image")],
    };
    for list in [of_scene, of_mod, loaded_by_mod] {
        let output = exits(example("projects/hello_web"), &list);
        assert_eq!(
            output.status.code(),
            Some(EXIT_FAILURE.into()),
            "{output:?}"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        let expected = "error: the project shows an image, `mark.png`,";
        assert!(stderr.contains(expected), "{stderr}");
        assert!(!stderr.contains("panicked"), "{stderr}");
    }
}

/// What the runtime says of the project in `project_dir` with `list`, once it has ended by itself.
fn exits(project_dir: PathBuf, list: &ModList) -> Output {
    let temp = tempfile::tempdir().unwrap();
    let mods = temp.path().join("mods.toml");
    list.write(&mods).unwrap();
    let mut child = start(project_dir, mods);
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > TIMEOUT {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

/// Starts the runtime in minimal mode.
fn start(project_dir: PathBuf, mods: PathBuf) -> Child {
    let launch = Launch {
        project_dir,
        minimal: true,
        debug: false,
        args: Vec::new(),
        mods: Some(mods),
    };
    Command::new(env!("CARGO_BIN_EXE_rune-rt"))
        .args(launch.args(1))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// The mod of `hello_web`, without a config.
fn spinner() -> LaunchMod {
    LaunchMod {
        // Not what the mod calls itself.
        id: "text".into(),
        version: "0.1.0".parse().unwrap(),
        dir: example("projects/hello_web/mods/spinner"),
        entry: "spinner.wasm".into(),
        config: None,
    }
}

/// Builds the mod that is also tested in a browser, with `feature`.
fn bench(feature: &str) -> LaunchMod {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    // One for each feature, since tests run at the same time.
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bench-{feature}"));
    let status = Command::new(env!("CARGO"))
        .args(["build", "--quiet", "--locked", "--release"])
        .args(["--target", "wasm32-wasip2", "--features", feature])
        .arg("--manifest-path")
        .arg(crates.join("xtask/mods/bench/Cargo.toml"))
        .arg("--target-dir")
        .arg(&target)
        .status()
        .unwrap();
    assert!(status.success(), "the mod was not built: {status}");
    LaunchMod {
        id: "bench".into(),
        version: "0.1.0".parse().unwrap(),
        dir: target.join("wasm32-wasip2/release"),
        entry: "bench.wasm".into(),
        config: None,
    }
}

/// The absolute path of `path` in `examples`.
fn example(path: &str) -> PathBuf {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    std::path::absolute(examples.join(path)).unwrap()
}

/// Runs the project in `project_dir` with `mods`, and the scenes in the file `scenes`, until that prints a line with `greeting`.
/// Returns the lines before it.
fn runs(
    project_dir: PathBuf,
    mods: Vec<LaunchMod>,
    scenes: Option<PathBuf>,
    greeting: &str,
) -> Vec<String> {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mods.toml");
    ModList { scenes, mods }.write(&path).unwrap();
    let mut child = start(project_dir, path);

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
    stdout
}
