use rune_toolchain::{Launch, LaunchError, LaunchMod, ModList, Toolchain};
use std::ffi::OsString;
use std::path::PathBuf;

fn project_dir() -> PathBuf {
    std::env::temp_dir().join("my project")
}

fn args(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

#[test]
fn arguments_round_trip() {
    for (minimal, debug) in [(false, false), (true, false), (false, true), (true, true)] {
        let launch = Launch {
            project_dir: project_dir(),
            minimal,
            debug,
            args: Vec::new(),
            mods: None,
        };
        assert_eq!(Launch::parse(launch.args(1)), Ok((1, launch)));
    }
}

#[test]
fn writes_version_1_arguments() {
    let launch = Launch {
        project_dir: project_dir(),
        minimal: true,
        debug: false,
        args: Vec::new(),
        mods: None,
    };
    let mut expected = args(&["--contract", "1", "--minimal", "--"]);
    expected.push(project_dir().into_os_string());
    assert_eq!(launch.args(1), expected);
}

#[test]
fn passes_project_arguments_as_they_are() {
    let launch = Launch {
        project_dir: project_dir(),
        minimal: false,
        debug: false,
        args: args(&["--level", "2", "--minimal", "--", "--contract"]),
        mods: None,
    };
    let mut expected = args(&["--contract", "1", "--"]);
    expected.push(project_dir().into_os_string());
    expected.extend(launch.args.clone());
    assert_eq!(launch.args(1), expected);
    // After the project directory, nothing is read as an option of the runtime.
    assert_eq!(Launch::parse(launch.args(1)), Ok((1, launch)));
}

#[test]
fn project_dir_may_look_like_an_option() {
    let dir = std::env::temp_dir().join("--minimal");
    let mut input = args(&["--contract", "1", "--"]);
    input.push(dir.clone().into_os_string());
    let (_, launch) = Launch::parse(input).unwrap();
    assert_eq!(launch.project_dir, dir);
    assert!(!launch.minimal);
}

#[test]
fn rejects_what_it_does_not_understand() {
    let dir = project_dir().to_string_lossy().into_owned();

    assert_eq!(Launch::parse(args(&[])), Err(LaunchError::NoContract));
    assert_eq!(
        Launch::parse(args(&["--", &dir])),
        Err(LaunchError::NoContract)
    );
    assert_eq!(
        Launch::parse(args(&["--contract", "one", "--", &dir])),
        Err(LaunchError::NoContract)
    );
    assert_eq!(
        Launch::parse(args(&["--contract", "2", "--", &dir])),
        Err(LaunchError::UnsupportedContract(2))
    );
    assert_eq!(
        Launch::parse(args(&["--contract", "1"])),
        Err(LaunchError::NoProject)
    );
    assert_eq!(
        Launch::parse(args(&["--contract", "1", "--"])),
        Err(LaunchError::NoProject)
    );
    assert_eq!(
        Launch::parse(args(&["--contract", "1", "--fullscreen", "--", &dir])),
        Err(LaunchError::UnexpectedArgument("--fullscreen".into()))
    );
    assert_eq!(
        Launch::parse(args(&["--contract", "1", "--", "relative"])),
        Err(LaunchError::RelativeProject("relative".into()))
    );
}

#[test]
fn command_uses_newest_common_contract() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(
        temp.path().join("toolchain.toml"),
        "version = \"0.1.0\"\ncontracts = [1, 7]\nexecutable = \"bin/rune-rt\"\n",
    )
    .unwrap();
    let toolchain = Toolchain::from_dir(temp.path(), None).unwrap();
    let launch = Launch {
        project_dir: project_dir(),
        minimal: false,
        debug: false,
        args: Vec::new(),
        mods: None,
    };

    let command = toolchain.command(&launch).unwrap();
    assert_eq!(command.get_program(), toolchain.executable.as_os_str());
    let given: Vec<OsString> = command.get_args().map(OsString::from).collect();
    assert_eq!(given, launch.args(1));

    std::fs::write(
        temp.path().join("toolchain.toml"),
        "version = \"0.1.0\"\ncontracts = [7]\nexecutable = \"bin/rune-rt\"\n",
    )
    .unwrap();
    let toolchain = Toolchain::from_dir(temp.path(), None).unwrap();
    assert!(toolchain.command(&launch).is_none());
}

#[test]
fn passes_the_mod_list() {
    let mods = std::env::temp_dir().join("mods.toml");
    let launch = Launch {
        project_dir: project_dir(),
        minimal: false,
        debug: false,
        args: args(&["--mods", "x"]),
        mods: Some(mods.clone()),
    };
    let mut expected = args(&["--contract", "1", "--mods"]);
    expected.push(mods.into_os_string());
    expected.push("--".into());
    expected.push(project_dir().into_os_string());
    expected.extend(args(&["--mods", "x"]));
    assert_eq!(launch.args(1), expected);
    assert_eq!(Launch::parse(launch.args(1)), Ok((1, launch)));

    let dir = project_dir().to_string_lossy().into_owned();
    assert_eq!(
        Launch::parse(args(&["--contract", "1", "--mods"])),
        Err(LaunchError::NoModList)
    );
    assert_eq!(
        Launch::parse(args(&[
            "--contract",
            "1",
            "--mods",
            "mods.toml",
            "--",
            &dir
        ])),
        Err(LaunchError::RelativeModList("mods.toml".into()))
    );
}

#[test]
fn mod_lists_round_trip_and_are_checked() {
    let dir = std::env::temp_dir().join("mods").join("physics");
    let module = |id: &str, dir: PathBuf, entry: &str| LaunchMod {
        id: id.into(),
        name: None,
        version: "1.2.0".parse().unwrap(),
        dir,
        entry: entry.into(),
        config: None,
    };
    let configured = |id: &str, name: &str, config: PathBuf| LaunchMod {
        name: Some(name.into()),
        config: Some(config),
        ..module(id, dir.clone(), "physics.wasm")
    };
    let config = dir.join("physics.json");
    let list = ModList {
        scenes: Some(dir.join("scenes.json")),
        mods: vec![
            module("ui", dir.clone(), "ui.wasm"),
            configured("physics", "@alice/physics", config.clone()),
        ],
    };
    let path = std::path::Path::new("mods.toml");
    assert_eq!(ModList::from_toml(&list.to_toml(), path).unwrap(), list);

    // Older runtimes know none of these, and refuse what they do not know.
    let plain = ModList {
        scenes: None,
        mods: vec![module("ui", dir.clone(), "ui.wasm")],
    };
    for field in ["name", "config", "scenes"] {
        assert!(!plain.to_toml().contains(field), "{field}");
    }
    let bad = ModList {
        scenes: Some("scenes.json".into()),
        ..plain
    };
    assert!(ModList::from_toml(&bad.to_toml(), path).is_err());

    for bad in [
        vec![module("Physics", dir.clone(), "physics.wasm")],
        vec![module("physics", "relative".into(), "physics.wasm")],
        vec![module("physics", dir.clone(), "../physics.wasm")],
        vec![
            module("physics", dir.clone(), "physics.wasm"),
            module("physics", dir.clone(), "physics.wasm"),
        ],
        vec![configured("physics", "physics", "physics.json".into())],
        vec![
            configured("a", "physics", config.clone()),
            configured("b", "physics", config.clone()),
        ],
        vec![LaunchMod {
            name: None,
            ..configured("physics", "physics", config.clone())
        }],
        vec![LaunchMod {
            config: None,
            ..configured("physics", "physics", config.clone())
        }],
    ] {
        let list = ModList {
            scenes: None,
            mods: bad,
        };
        let text = list.to_toml();
        assert!(ModList::from_toml(&text, path).is_err(), "{text}");
    }
}
