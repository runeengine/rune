//! `rune run` with an rpak, with a toolchain whose runtimes are scripts.
#![cfg(unix)]

use rpak::Package;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PROJECT: &str = r#"
[project]
name = "game"
version = "0.1.0"

[compat]
rune = "0.0.3"

[mods]
physics = "@alice/physics@1.2"
ui = { path = "../only/where/it/was/made" }
"#;

/// Says how it was started, and the mods it was given.
const RUNTIME: &str = "#!/bin/sh\necho \"$0 $*\"\nwhile [ $# -gt 0 ] && [ \"$1\" != --mods ]; do shift; done\n[ $# -lt 2 ] || cat \"$2\"\n";

struct Setup {
    dir: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        let setup = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        let toolchain = setup.path("home/toolchains/0.0.3");
        fs::create_dir_all(toolchain.join("web")).unwrap();
        fs::write(
            toolchain.join("toolchain.toml"),
            "version = \"0.0.3\"\ncontracts = [1]\nexecutable = \"rune-rt\"\n",
        )
        .unwrap();
        for executable in ["rune-rt", "web/rune-web-server"] {
            let path = toolchain.join(executable);
            fs::write(&path, RUNTIME).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        setup
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    /// Writes an rpak whose mods are for Rune `compat`.
    fn write_rpak(&self, compat: &str) -> PathBuf {
        let module = |name: &str, version: &str| {
            let toml = format!(
                "[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"mod.wasm\"\n\
                 [compat]\nrune = \"{compat}\"\n"
            );
            rmod::Package::new(toml, b"component".to_vec()).unwrap()
        };
        let mods = [
            (
                Some("physics".to_owned()),
                module("@alice/physics", "1.2.3"),
            ),
            (Some("ui".to_owned()), module("ui", "0.1.0")),
        ];
        let assets = BTreeMap::from([("img/a.png".to_owned(), b"png".to_vec())]);
        let package = Package::new(PROJECT.to_owned(), None, mods, assets).unwrap();
        let path = self.path("game.rpak");
        fs::write(&path, package.to_archive()).unwrap();
        path
    }

    fn run(&self, path: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rune"))
            .args(["run", "--offline"])
            .arg(path)
            .args(args)
            .env("RUNE_HOME", self.path("home"))
            .output()
            .unwrap()
    }

    /// The rpaks that are unpacked, and what is left of any other.
    fn unpacked(&self) -> Vec<PathBuf> {
        fs::read_dir(self.path("home/cache/rpaks"))
            .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
            .unwrap_or_default()
    }
}

#[test]
fn mods_that_only_others_need_are_run_too() {
    let setup = Setup::new();
    let module = |name: &str, needs: &str| {
        let toml = format!(
            "[mod]\nname = \"{name}\"\nversion = \"1.2.3\"\nentry = \"mod.wasm\"\n\
             [dependencies]\n{needs}"
        );
        rmod::Package::new(toml, b"component".to_vec()).unwrap()
    };
    let mods = [
        (
            Some("ui".to_owned()),
            module("ui", "paths = \"@bob/paths@1\"\n"),
        ),
        (None, module("@bob/paths", "grid = \"@bob/grid@1\"\n")),
        (None, module("@bob/grid", "")),
        (Some("bob-grid".to_owned()), module("@alice/grid", "")),
    ];
    let project = PROJECT.replace(
        "physics = \"@alice/physics@1.2\"",
        "bob-grid = \"@alice/grid@1\"",
    );
    let package = Package::new(project, None, mods, BTreeMap::new()).unwrap();
    let rpak = setup.path("game.rpak");
    fs::write(&rpak, package.to_archive()).unwrap();
    let output = setup.run(&rpak, &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let [dir] = setup.unpacked().try_into().unwrap();
    // Each has an id that the runtime takes, and no two the same.
    for (id, path) in [
        ("bob-grid", "mods/bob-grid"),
        ("ui", "mods/ui"),
        ("bob-grid-2", "deps/@bob/grid"),
        ("bob-paths", "deps/@bob/paths"),
    ] {
        let dir = dir.join(path);
        let listed = format!(
            "id = \"{id}\"\nversion = \"1.2.3\"\ndir = \"{}\"",
            dir.display()
        );
        assert!(stdout.contains(&listed), "{stdout}");
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn runs_unpacked_with_the_mods_it_bundles() {
    let setup = Setup::new();
    let rpak = setup.write_rpak("0.0.3");
    // Neither the mod store nor a registry has the mods.
    let output = setup.run(&rpak, &["--", "--level", "2"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let [dir] = setup.unpacked().try_into().unwrap();
    assert_eq!(fs::read(dir.join("assets/img/a.png")).unwrap(), b"png");
    // Runtimes only start in a directory with one.
    assert!(dir.join("rune.toml").is_file());

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let started = format!("-- {} --level 2", dir.display());
    assert!(stdout.contains(&started), "{stdout}");
    for name in ["physics", "ui"] {
        let dir = dir.join("mods").join(name);
        assert!(stdout.contains(dir.to_str().unwrap()), "{stdout}");
        // Runtimes only take names without a scope.
        assert!(stdout.contains(&format!("id = \"{name}\"")), "{stdout}");
    }

    // Not unpacked again.
    fs::write(dir.join("kept"), "").unwrap();
    let output = setup.run(&rpak, &["--web"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        stdout.contains("web/rune-web-server --contract 1"),
        "{stdout}"
    );
    assert_eq!(setup.unpacked(), std::slice::from_ref(&dir));
    assert!(dir.join("kept").is_file());
}

#[test]
fn an_rpak_that_cannot_run_is_refused() {
    let setup = Setup::new();
    let bad = setup.path("bad.rpak");
    fs::write(&bad, "not an rpak").unwrap();
    let output = setup.run(&bad, &[]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("bad.rpak: invalid rpak archive"),
        "{message}"
    );
    assert!(setup.unpacked().is_empty());

    let output = setup.run(&setup.write_rpak("0.0.2"), &[]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("physics"), "{message}");

    let other = setup.path("game.zip");
    fs::write(&other, "").unwrap();
    let message = stderr(&setup.run(&other, &[]));
    assert!(message.contains("not a directory or an rpak"), "{message}");
}

impl Setup {
    /// Packs a project without mods and runs it, which unpacks it. Returns the start of its hash.
    fn unpack(&self, name: &str, version: &str, asset: &str) -> String {
        let project = format!(
            "[project]\nname = \"{name}\"\nversion = \"{version}\"\n\n[compat]\nrune = \"0.0.3\"\n"
        );
        let assets = BTreeMap::from([("a.txt".to_owned(), asset.as_bytes().to_vec())]);
        let path = self.path("other.rpak");
        let archive = Package::new(project, None, [], assets)
            .unwrap()
            .to_archive();
        fs::write(&path, archive).unwrap();
        let before = self.unpacked();
        assert!(self.run(&path, &[]).status.success());
        let new = self
            .unpacked()
            .into_iter()
            .find(|dir| !before.contains(dir));
        let hash = new.unwrap().file_name().unwrap().to_owned();
        hash.into_string().unwrap()[..12].to_owned()
    }

    fn rpak(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rune"))
            .arg("rpak")
            .args(args)
            .env("RUNE_HOME", self.path("home"))
            .output()
            .unwrap()
    }

    /// The lines `rune rpak list` starts with, each without the size.
    fn listed(&self) -> Vec<String> {
        let output = self.rpak(&["list"]);
        assert!(output.status.success(), "{}", stderr(&output));
        let stdout = String::from_utf8(output.stdout).unwrap();
        let lines = stdout.lines().filter_map(|line| line.split_once(")  "));
        lines.map(|(rpak, _)| format!("{rpak})")).collect()
    }
}

#[test]
fn unpacked_rpaks_are_listed_and_removed() {
    let setup = Setup::new();
    assert!(setup.listed().is_empty());
    assert!(setup.rpak(&["clean"]).status.success());

    // Versions are not sorted as text, and one can be built twice.
    let new = setup.unpack("game", "0.10.0", "a");
    let old = setup.unpack("game", "0.9.0", "a");
    let other = setup.unpack("gamer", "0.9.0", "a");
    let again = setup.unpack("gamer", "0.9.0", "b");
    setup.unpack("@alice/game", "0.9.0", "a");
    assert!(
        setup
            .rpak(&["remove", "@alice/game@0.9.0"])
            .status
            .success()
    );
    let mut gamers = [other.clone(), again].map(|hash| format!("gamer 0.9.0 ({hash})"));
    gamers.sort();
    let game = [
        format!("game 0.9.0 ({old})"),
        format!("game 0.10.0 ({new})"),
    ];
    assert_eq!(setup.listed(), [&game[..], &gamers[..]].concat());

    // One that is not there: nothing is removed.
    let output = setup.rpak(&["remove", "game", "gam"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("`gam`"), "{}", stderr(&output));
    assert_eq!(setup.listed().len(), 4);

    assert!(setup.rpak(&["remove", "game@0.9.0"]).status.success());
    assert_eq!(setup.listed(), [&game[1..], &gamers[..]].concat());
    assert!(setup.rpak(&["remove", &other, "game"]).status.success());
    assert_eq!(setup.listed().len(), 1);

    // What was left half removed goes too, but not what may be being unpacked.
    let cache = setup.path("home/cache/rpaks");
    fs::create_dir_all(cache.join(".new-1")).unwrap();
    fs::create_dir_all(cache.join(".old-1")).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    let dir = fs::File::open(cache.join(".old-1")).unwrap();
    dir.set_modified(old).unwrap();
    assert!(setup.rpak(&["clean", "--dry-run"]).status.success());
    assert_eq!(setup.unpacked().len(), 3);
    assert!(setup.rpak(&["clean"]).status.success());
    assert_eq!(setup.unpacked(), [cache.join(".new-1")]);
}

#[test]
fn an_rpak_that_is_running_is_not_removed() {
    let setup = Setup::new();
    // Runs until it is told to stop.
    let stop = setup.path("stop");
    let runtime = format!(
        "#!/bin/sh\ntouch '{0}/started'\nwhile [ ! -e '{0}/stop' ]; do sleep 0.05; done\n",
        setup.dir.path().display()
    );
    fs::write(setup.path("home/toolchains/0.0.3/rune-rt"), runtime).unwrap();
    let mut game = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["run", "--offline"])
        .arg(setup.write_rpak("0.0.3"))
        .env("RUNE_HOME", setup.path("home"))
        .spawn()
        .unwrap();
    while !setup.path("started").exists() {
        assert!(game.try_wait().unwrap().is_none());
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let removed = setup.rpak(&["remove", "game"]);
    let cleaned = setup.rpak(&["clean"]);
    let kept = setup.unpacked().len();
    fs::write(stop, "").unwrap();
    assert!(game.wait().unwrap().success());
    assert!(!removed.status.success());
    assert!(cleaned.status.success());
    for output in [removed, cleaned] {
        assert!(
            stderr(&output).contains("is running"),
            "{}",
            stderr(&output)
        );
    }
    assert_eq!(kept, 1);

    assert!(setup.rpak(&["remove", "game"]).status.success());
    assert!(setup.unpacked().is_empty());
}

#[test]
fn an_rpak_for_other_runtimes_is_not_run() {
    let setup = Setup::new();
    let project = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n[compat]\nother = \"1\"\n";
    let package = Package::new(project.to_owned(), None, [], BTreeMap::new()).unwrap();
    let path = setup.path("game.rpak");
    fs::write(&path, package.to_archive()).unwrap();
    let output = setup.run(&path, &[]);
    assert!(!output.status.success());
    let stderr = stderr(&output);
    assert!(
        stderr.contains("works with `other`, not with `rune`"),
        "{stderr}"
    );
}

#[test]
fn what_mods_require_is_checked_before_the_start() {
    let setup = Setup::new();
    let write = |ui: &str, paths: &str| {
        let module = |name: &str, more: &str| {
            let toml = format!(
                "[mod]\nname = \"{name}\"\nversion = \"1.2.3\"\nentry = \"mod.wasm\"\n{more}"
            );
            rmod::Package::new(toml, b"component".to_vec()).unwrap()
        };
        let dependency = "[dependencies]\npaths = \"@bob/paths@1\"\n";
        let mods = [
            (
                Some("ui".to_owned()),
                module("ui", &format!("{dependency}[runtime.rune]\n{ui}\n")),
            ),
            (
                None,
                module("@bob/paths", &format!("[runtime.rune]\n{paths}\n")),
            ),
        ];
        let project = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n\
                       [compat]\nrune = \"0.0.3\"\n[mods]\nui = { path = \"ui\" }\n";
        let package = Package::new(project.to_owned(), None, mods, BTreeMap::new()).unwrap();
        let path = setup.path("game.rpak");
        fs::write(&path, package.to_archive()).unwrap();
        path
    };
    let has = |features: &str| {
        let toml =
            format!("version = \"0.0.3\"\ncontracts = [1]\nexecutable = \"rune-rt\"\n{features}\n");
        fs::write(setup.path("home/toolchains/0.0.3/toolchain.toml"), toml).unwrap();
    };
    let refused = |output: &Output, lines: &[&str]| {
        assert!(!output.status.success());
        assert!(!String::from_utf8_lossy(&output.stdout).contains("--contract"));
        let message = stderr(output);
        for line in lines {
            assert!(message.contains(line), "{line} is not in {message}");
        }
    };

    let path = write("requires = [\"render2d\"]", "requires = [\"audio\"]");
    let all = [
        "`ui` 1.2.3 requires `render`, `render2d`\n",
        "`@bob/paths` 1.2.3 (needed by another mod) requires `audio`\n",
    ];
    has("features = [\"render\", \"render2d\", \"audio\", \"newer\"]");
    for args in [&[][..], &["--web"]] {
        let output = setup.run(&path, args);
        assert!(output.status.success(), "{}", stderr(&output));
    }
    let output = setup.run(&path, &["--minimal"]);
    refused(&output, &all);
    refused(&output, &["with --minimal", "run it without --minimal"]);

    // Only what is missing is named, in a browser too.
    has("features = [\"render\", \"render2d\"]");
    for args in [&[][..], &["--web"]] {
        let output = setup.run(&path, args);
        refused(&output, &["with toolchain 0.0.3", all[1]]);
        assert!(!stderr(&output).contains("`ui`"), "{}", stderr(&output));
    }
    // A runtime that does not say what it has, has nothing.
    has("");
    refused(&setup.run(&path, &[]), &all);

    // What requires nothing runs anywhere.
    let path = write("", "requires = []");
    for args in [&[][..], &["--minimal"]] {
        let output = setup.run(&path, args);
        assert!(output.status.success(), "{}", stderr(&output));
    }

    // Every mod with a name that is not known, without commanding the terminal.
    let path = write("requires = [\"render4d\"]", "requires = [\"\\u001b[2J\"]");
    let output = setup.run(&path, &[]);
    refused(
        &output,
        &["mod `ui` 1.2.3: ", "render4d", "mod `@bob/paths` 1.2.3"],
    );
    assert!(!stderr(&output).contains('\u{1b}'), "{}", stderr(&output));
}

#[test]
fn configs_in_an_rpak_are_checked_and_given_to_the_runtime() {
    let setup = Setup::new();
    let run = |config: &str| {
        let schema = r#"{
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "properties": {
                "speed": { "type": "number" },
                "image": { "type": "string", "x-rune-asset": "image" }
            }
        }"#;
        let manifest = "[mod]\nname = \"@alice/ui\"\nversion = \"0.1.0\"\nentry = \"mod.wasm\"\n\
                        [config]\nschema = \"config.schema.json\"\n";
        let files = [
            ("rmod.toml", manifest),
            ("mod.wasm", "component"),
            ("config.schema.json", schema),
        ];
        let files = files.map(|(path, data)| (path.to_owned(), data.as_bytes().to_vec()));
        let ui = rmod::Package::from_files(files.into()).unwrap();
        let project = "[project]\nname = \"game\"\nversion = \"0.1.0\"\n\
                       [compat]\nrune = \"0.0.3\"\n[mods]\nui = { path = \"ui\" }\n";
        // Hidden, as `.rpakignore` can allow.
        let assets = BTreeMap::from([(".img/a.png".to_owned(), b"png".to_vec())]);
        let package = Package::new(
            project.to_owned(),
            None,
            [(Some("ui".to_owned()), ui)],
            assets,
        )
        .unwrap()
        .with_configs([("ui".to_owned(), config.to_owned())].into())
        .unwrap();
        let path = setup.path("game.rpak");
        fs::write(&path, package.to_archive()).unwrap();
        setup.run(&path, &[])
    };
    let output = run("speed = 2\n");
    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("name = \"@alice/ui\""), "{stdout}");
    let config = stdout
        .lines()
        .find_map(|line| line.strip_prefix("config = \"")?.strip_suffix('"'))
        .unwrap_or_else(|| panic!("no config in {stdout}"));
    let json = fs::read_to_string(config).unwrap();
    assert_eq!(json, r#"{"speed":2}"#);

    let output = run("speed = \"fast\"\n");
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("config/ui.toml: `speed`"), "{message}");

    let output = run("image = \".img/a.png\"\n");
    assert!(output.status.success(), "{}", stderr(&output));
    let output = run("image = \"b.png\"\n");
    assert!(!output.status.success());
    let message = stderr(&output);
    let expected = "config/ui.toml: `image`: there is no file `assets/b.png`";
    assert!(message.contains(expected), "{message}");

    // Whoever made the rpak does not get to command the terminal.
    let output = run("speed = \u{1b}[2J\n");
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("config/ui.toml: "), "{message}");
    assert!(!message.contains('\u{1b}'), "{message:?}");
}

#[test]
fn scenes_in_an_rpak_are_checked_and_given_to_the_runtime() {
    let setup = Setup::new();
    let run = |scene: &str| {
        let project =
            "[project]\nname = \"game\"\nversion = \"0.1.0\"\n[compat]\nrune = \"0.0.3\"\n";
        let package = Package::new(project.to_owned(), None, [], BTreeMap::new())
            .unwrap()
            .with_scenes([("main".to_owned(), scene.to_owned())].into())
            .unwrap();
        let path = setup.path("game.rpak");
        fs::write(&path, package.to_archive()).unwrap();
        setup.run(&path, &[])
    };
    let output = run("[[entity]]\nname = 'a'\nrune.transform = { rotation = 90 }\n");
    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let scenes = stdout
        .lines()
        .find_map(|line| line.strip_prefix("scenes = \"")?.strip_suffix('"'))
        .unwrap_or_else(|| panic!("no scenes in {stdout}"));
    let json = fs::read_to_string(scenes).unwrap();
    let expected = r#"{"main":[{"name":"a","rune":{"transform":{"rotation":90}}}]}"#;
    assert_eq!(json, expected);

    // Whoever made the rpak does not get to command the terminal.
    let output =
        run("[[entity]]\nname = \"\\u001b[2J\"\nrune.transform = { rotation = '\\u001b' }\n");
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(message.contains("`rune.transform.rotation`"), "{message}");
    assert!(!message.contains('\u{1b}'), "{message}");
}
