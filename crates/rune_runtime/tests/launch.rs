//! Starting the runtime executable the way a front does. These cases fail before an app
//! starts, so no window opens.

use rune_toolchain::{EXIT_FAILURE, EXIT_USAGE, Launch, LaunchMod, ModList};
use std::path::PathBuf;
use std::process::{Command, Output};

fn runtime() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rune-rt"))
}

fn code(output: &Output) -> i32 {
    output.status.code().expect("the runtime exited")
}

#[test]
fn reports_its_version() {
    let output = runtime().arg("--version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.starts_with(&format!("rune-rt {}", env!("CARGO_PKG_VERSION"))));
}

#[test]
fn rejects_unknown_invocations() {
    for args in [
        &[][..],
        &["path/to/project"],
        &["--contract", "999", "--", "/project"],
    ] {
        let output = runtime().args(args).output().unwrap();
        assert_eq!(code(&output), i32::from(EXIT_USAGE), "{args:?}");
    }
}

#[test]
fn fails_on_a_project_it_cannot_read() {
    let temp = tempfile::tempdir().unwrap();
    let launch = Launch {
        project_dir: temp.path().to_path_buf(),
        minimal: true,
        debug: false,
        args: Vec::new(),
        mods: None,
    };
    let output = runtime().args(launch.args(1)).output().unwrap();
    assert_eq!(code(&output), i32::from(EXIT_FAILURE));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("rune.toml"), "{stderr}");
}

#[test]
fn fails_on_a_mod_list_it_cannot_read() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("rune.toml"), "").unwrap();
    let mods = temp.path().join("mods.toml");
    // A relative directory: the front always gives absolute ones.
    std::fs::write(
        &mods,
        "[[mod]]\nid = \"a\"\nversion = \"1.0.0\"\ndir = \"mods/a\"\nentry = \"a.wasm\"\n",
    )
    .unwrap();
    for mods in [mods, temp.path().join("missing.toml")] {
        let launch = Launch {
            project_dir: temp.path().to_path_buf(),
            minimal: true,
            debug: false,
            args: Vec::new(),
            mods: Some(PathBuf::from(&mods)),
        };
        let output = runtime().args(launch.args(1)).output().unwrap();
        assert_eq!(code(&output), i32::from(EXIT_FAILURE));
        let stderr = String::from_utf8_lossy(&output.stderr);
        let name = mods.file_name().unwrap().to_string_lossy();
        assert!(stderr.contains(name.as_ref()), "{stderr}");
    }
}

#[test]
fn fails_on_a_mod_whose_entry_is_missing() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("rune.toml"), "").unwrap();
    let mod_dir = temp.path().join("mods").join("a");
    std::fs::create_dir_all(&mod_dir).unwrap();
    let mods = temp.path().join("mods.toml");
    ModList {
        scenes: None,
        mods: vec![LaunchMod {
            id: "a".into(),
            name: None,
            version: "1.0.0".parse().unwrap(),
            dir: mod_dir,
            entry: "a.wasm".into(),
            config: None,
        }],
    }
    .write(&mods)
    .unwrap();
    let launch = Launch {
        project_dir: temp.path().to_path_buf(),
        minimal: true,
        debug: false,
        args: Vec::new(),
        mods: Some(mods),
    };
    let output = runtime().args(launch.args(1)).output().unwrap();
    assert_eq!(code(&output), i32::from(EXIT_FAILURE));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("a.wasm"), "{stderr}");
}
