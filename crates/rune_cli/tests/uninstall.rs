//! `rune self uninstall` on copies of the executable, in a home directory laid out as dist's
//! shell installer leaves it.
#![cfg(unix)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const APP_NAME: &str = "runeengine_cli";

/// A home directory with `rune` copied to `<home>/<bin>/rune`.
struct Home {
    dir: tempfile::TempDir,
    exe: PathBuf,
}

impl Home {
    fn new(bin: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join(bin).join("rune");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        // Not `fs::copy`: a process that another test starts meanwhile would inherit the copy, open
        // for writing, and until it closes it the copy cannot be run ("Text file busy").
        let copied = Command::new("cp")
            .arg(env!("CARGO_BIN_EXE_rune"))
            .arg(&exe)
            .status();
        assert!(copied.unwrap().success());
        Self { dir, exe }
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn write(&self, path: &str, content: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// The receipt of an installer that installed in `prefix`.
    fn write_receipt(&self, prefix: &Path) {
        self.write(
            &format!(".config/{APP_NAME}/{APP_NAME}-receipt.json"),
            &format!(
                r#"{{"binaries":["rune"],"install_layout":"flat","install_prefix":"{}"}}"#,
                prefix.display()
            ),
        );
    }

    /// The lines a dry run prints.
    fn dry_run(&self, args: &[&str]) -> Vec<String> {
        let output = self.uninstall(&[&["--dry-run"], args].concat());
        assert!(output.status.success(), "{}", stderr(&output));
        let stdout = String::from_utf8(output.stdout).unwrap();
        stdout.lines().map(str::to_owned).collect()
    }

    /// Every file and its content.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut dirs = vec![self.dir.path().to_owned()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    let content = fs::read(&path).unwrap();
                    files.insert(path, content);
                }
            }
        }
        files
    }

    fn uninstall(&self, args: &[&str]) -> Output {
        Command::new(&self.exe)
            .args(["self", "uninstall"])
            .args(args)
            .env_clear()
            .env("HOME", self.dir.path())
            .output()
            .unwrap()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn removes_what_the_installer_installed_and_the_data() {
    let home = Home::new(".rune/bin");
    let line = format!("\n. \"$HOME/.config/{APP_NAME}/env.sh\"\n");
    home.write_receipt(&home.path(".rune/bin"));
    home.write(&format!(".config/{APP_NAME}/env.sh"), "");
    home.write(&format!(".config/{APP_NAME}/env.fish"), "");
    home.write(".profile", &format!("alias a=b\n{line}"));
    home.write(".zshrc", &line);
    home.write(".bashrc", "untouched\n");
    let fish = format!(".config/fish/conf.d/{APP_NAME}.env.fish");
    home.write(
        &fish,
        &format!("\nsource \"$HOME/.config/{APP_NAME}/env.fish\"\n"),
    );
    home.write(".rune/credentials.toml", "");
    home.write(".rune/toolchains/0.0.2/toolchain.toml", "");
    home.write(".rune/cache/runs/a/mods.toml", "");
    home.write(".rune/cache/rpaks/a/rune.toml", "");
    home.write(".rune/html/saves.toml", "");

    // Without a terminal, it does not go on without being told to.
    let output = home.uninstall(&[]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("--yes"), "{}", stderr(&output));
    assert!(home.exe.is_file());

    // A dry run names all of it, and touches nothing.
    let config = format!(".config/{APP_NAME}");
    let before = home.files();
    let said = home.dry_run(&[]);
    let expected = [
        ("update", ".profile"),
        ("update", ".zshrc"),
        ("remove", &fish),
        ("remove", ".rune/bin/rune"),
        ("remove", ".rune/bin"),
        ("remove", &format!("{config}/env.sh")),
        ("remove", &format!("{config}/env.fish")),
        ("remove", &format!("{config}/{APP_NAME}-receipt.json")),
        ("remove", &config),
        ("remove", ".rune/toolchains"),
        ("remove", ".rune/cache/runs"),
        ("remove", ".rune/cache/rpaks"),
        ("remove", ".rune/html"),
        ("remove", ".rune/credentials.toml"),
        ("remove", ".rune/cache"),
        ("remove", ".rune"),
    ]
    .map(|(verb, path)| format!("would {verb} {}", home.path(path).display()));
    assert_eq!(said, expected);
    assert_eq!(home.files(), before);
    // Nor with `--yes`.
    assert_eq!(home.dry_run(&["--yes"]), expected);
    assert_eq!(home.files(), before);

    let output = home.uninstall(&["--yes"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!home.path(".rune/bin").exists());
    assert!(!home.path(&format!(".config/{APP_NAME}")).exists());
    assert!(!home.path(&fish).exists());
    let read = |path| fs::read_to_string(home.path(path)).unwrap();
    assert_eq!(read(".profile"), "alias a=b\n");
    assert_eq!(read(".zshrc"), "");
    assert_eq!(read(".bashrc"), "untouched\n");
    assert!(!home.path(".rune").exists());
}

#[test]
fn data_is_kept_when_asked_to() {
    let home = Home::new(".rune/bin");
    home.write_receipt(&home.path(".rune/bin"));
    home.write(".rune/credentials.toml", "");
    let said = home.dry_run(&["--keep-data"]);
    let kept = format!("would keep {}", home.path(".rune").display());
    assert_eq!(said.last(), Some(&kept));
    assert!(!said.iter().any(|line| line.contains("credentials")));
    let output = home.uninstall(&["--yes", "--keep-data"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!home.exe.exists());
    assert!(home.path(".rune/credentials.toml").is_file());
}

#[test]
fn files_that_are_not_runes_stay_in_its_directory() {
    let home = Home::new(".rune/bin");
    home.write_receipt(&home.path(".rune/bin"));
    home.write(".rune/mods/a/mod.toml", "");
    home.write(".rune/notes.txt", "");
    home.write("build/rune-rt", "");
    fs::create_dir(home.path(".rune/toolchains")).unwrap();
    std::os::unix::fs::symlink(home.path("build"), home.path(".rune/toolchains/dev")).unwrap();
    let kept = format!(
        "would keep {}: it has files that are not Rune's",
        home.path(".rune").display()
    );
    assert_eq!(home.dry_run(&[]).last(), Some(&kept));
    let output = home.uninstall(&["--yes"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!home.path(".rune/mods").exists());
    assert!(!home.path(".rune/toolchains").exists());
    assert!(home.path(".rune/notes.txt").is_file());
    assert!(home.path("build/rune-rt").is_file());
}

#[test]
fn a_shared_directory_stays() {
    let home = Home::new("bin");
    home.write_receipt(&home.path("bin"));
    home.write("bin/other", "");
    let bin = format!("would remove {}", home.path("bin").display());
    assert!(!home.dry_run(&[]).contains(&bin));
    let output = home.uninstall(&["--yes"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!home.exe.exists());
    assert!(home.path("bin/other").is_file());
}

#[test]
fn anything_else_is_only_explained() {
    // From Cargo, while the installer's is there too.
    let home = Home::new(".cargo/bin");
    home.write_receipt(&home.path(".rune/bin"));
    home.write(".rune/bin/rune", "");
    let output = home.uninstall(&["--yes"]);
    assert!(!output.status.success());
    let message = stderr(&output);
    assert!(
        message.contains("cargo uninstall runeengine_cli"),
        "{message}"
    );
    assert!(message.contains(".rune/bin/rune"), "{message}");
    assert!(home.exe.is_file());
    assert!(home.path(".rune/bin/rune").is_file());

    // `cargo install --root`, known by its record.
    let home = Home::new("tools/bin");
    home.write(
        "tools/.crates.toml",
        "[v1]\n\"runeengine_cli 0.1.2 (registry+https://github.com/rust-lang/crates.io-index)\" = [\"rune\"]\n",
    );
    let message = stderr(&home.uninstall(&["--yes"]));
    assert!(message.contains("cargo uninstall --root"), "{message}");
    assert!(home.exe.is_file());

    // From nothing known.
    let home = Home::new("somewhere");
    let message = stderr(&home.uninstall(&["--yes"]));
    assert!(message.contains("nothing was removed"), "{message}");
    assert!(home.exe.is_file());
}
