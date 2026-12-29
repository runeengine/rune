//! `cargo xtask setup`: what a fresh clone needs before working on it, as listed in
//! `CONTRIBUTING.md`. Running it again changes nothing.

use crate::{Result, tsc};
use std::path::Path;
use std::process::Command;

const HOOKS: &str = ".githooks";

/// Where the runtime's minimal-mode test looks for the mod it loads.
const TEST_MOD: &str = "crates/rune/examples/minimal_run/projects/hello_world/mods/minimal_mod";

/// Sets up the clone at `root`.
pub fn setup(root: &Path) -> Result<()> {
    turn_on_hooks(root)?;
    // What CI checks code with, and the target mods are built for.
    run(root, "rustup", &["component", "add", "rustfmt", "clippy"])?;
    run(root, "rustup", &["target", "add", "wasm32-wasip2"])?;
    // Its .wasm is not committed.
    run(
        root,
        "cargo",
        &[
            "run",
            "--package",
            "runeengine_rmod",
            "--example",
            "build_mod",
            "--locked",
            "--",
            "minimal_mod",
            "--out",
            TEST_MOD,
        ],
    )?;
    tsc::install(root)
}

/// Has git run the hooks in `.githooks`, unless the clone already uses hooks of its own.
fn turn_on_hooks(root: &Path) -> Result<()> {
    let output = Command::new("git")
        .args(["config", "--local", "--get", "core.hooksPath"])
        .current_dir(root)
        .output()?;
    let current = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if current.is_empty() || current == HOOKS {
        run(root, "git", &["config", "--local", "core.hooksPath", HOOKS])
    } else {
        eprintln!(
            "warning: core.hooksPath is already `{current}`, and is left so: call the hooks in \
             {HOOKS} from there, or set it to {HOOKS}"
        );
        Ok(())
    }
}

fn run(root: &Path, program: &str, args: &[&str]) -> Result<()> {
    let line = format!("{program} {}", args.join(" "));
    eprintln!("> {line}");
    let status = Command::new(program)
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|e| format!("cannot run `{program}`: {e}"))?;
    if !status.success() {
        return Err(format!("`{line}` failed ({status})").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hooks_of_the_clone_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let hooks_path = || {
            let output = Command::new("git")
                .args(["config", "--local", "core.hooksPath"])
                .current_dir(dir.path())
                .output()
                .unwrap();
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        run(dir.path(), "git", &["init", "--quiet"]).unwrap();
        for _ in 0..2 {
            turn_on_hooks(dir.path()).unwrap();
            assert_eq!(hooks_path(), HOOKS);
        }
        run(dir.path(), "git", &["config", "core.hooksPath", "mine"]).unwrap();
        turn_on_hooks(dir.path()).unwrap();
        assert_eq!(hooks_path(), "mine");
    }
}
