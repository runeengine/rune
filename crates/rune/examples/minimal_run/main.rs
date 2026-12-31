//! Runs one of the Rune projects in `examples/projects` of the repository.
//!
//! ```sh
//! cargo run -p runeengine --example minimal_run                        # runs `hello_world`
//! cargo run -p runeengine --example minimal_run -- <PROJECT> [--minimal] [--debug]
//! ```
//!
//! `<PROJECT>` is the name of a directory there and defaults to `hello_world`.
//! `--minimal` runs without window/rendering and `--debug` turns on debug mode.
//!
//! The library resolves no mods: like the `rune` front, the example resolves them with scribe
//! (from the project and the mod store, as `rune.lock` pins them) and passes the result.

use rune::{ModSource, RunOptions, Rune};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const DEFAULT_PROJECT: &str = "hello_world";

fn projects_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/projects")
}

/// Names of the projects there, sorted.
fn available_projects() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(projects_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("rune.toml").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// The mods of the project in `project_dir`, resolved as the front does.
fn resolve_mods(project_dir: &Path) -> Result<Vec<ModSource>, scribe::Error> {
    let store = scribe::RuneHome::from_env()?.mod_store();
    let mods = scribe::resolve_project(project_dir, &store)?;
    let ids = rune_manifest::mod_ids(mods.iter().map(|m| (m.alias.as_deref(), &*m.name)));
    Ok(ids
        .into_iter()
        .zip(mods)
        .map(|(name, module)| ModSource {
            entry: module
                .entry
                .strip_prefix(&module.dir)
                .expect("a mod's entry is inside its directory")
                .to_path_buf(),
            name,
            dir: module.dir,
            // `rune` reads and checks configs: here, mods get none.
            config: None,
        })
        .collect())
}

fn main() -> ExitCode {
    let mut project = None;
    let mut options = RunOptions::default();

    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--minimal" => options.minimal = true,
            "--debug" => options.debug = true,
            flag if flag.starts_with('-') => {
                eprintln!("error: unknown option `{flag}`");
                return ExitCode::FAILURE;
            }
            name if project.is_none() => project = Some(name.to_owned()),
            extra => {
                eprintln!("error: unexpected argument `{extra}`");
                return ExitCode::FAILURE;
            }
        }
    }

    let project = project.unwrap_or_else(|| DEFAULT_PROJECT.to_owned());
    options.project_dir = projects_dir().join(&project);
    if !options.project_dir.is_dir() {
        eprintln!(
            "error: no project `{project}` in {}; available: {}",
            projects_dir().display(),
            available_projects().join(", ")
        );
        return ExitCode::FAILURE;
    }

    options.mods = match resolve_mods(&options.project_dir) {
        Ok(mods) => mods,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    match Rune::new().with_options(options).run() {
        Ok(exit) if exit.is_success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
