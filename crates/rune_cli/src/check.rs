//! `rune check`: all that `rune run` does before it starts a runtime, to find what is wrong with a project.

use crate::cli::CheckArgs;
use crate::config::Purpose;
use crate::failures::Failures;
use crate::mods::Build;
use rune_toolchain::Override;
use scribe::output::{Failure, Format};
use semver::Version;
use serde::Serialize;
use std::path::Path;
use std::process::ExitCode;

/// What is printed with `--format`.
#[derive(Serialize)]
struct Checked {
    /// The installed runtime that the project would run with. Without one, what its mods require of it
    /// is not checked.
    runtime: Option<Version>,
    problems: Vec<Failure>,
}

pub fn command(args: &CheckArgs, toolchain: Option<&Override>) -> ExitCode {
    let mut runtime = None;
    let build = if args.no_build {
        Build::Never
    } else {
        Build::IfCargo
    };
    let problems = check(
        args.path.as_deref(),
        args.offline,
        build,
        toolchain,
        &mut runtime,
    );
    let problems = problems.err().map_or_else(Vec::new, |failures| failures.0);
    let code = if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };
    if args.output.format != Format::Text {
        return args.output.print_data(&Checked { runtime, problems }, code);
    }
    if problems.is_empty() {
        println!("no problems found");
    }
    Failures(problems).report();
    code
}

/// Finds what is wrong with the project in `path`, and the `runtime` it was checked for: that of `toolchain`, or
/// else of the one that the project would run with.
fn check(
    path: Option<&Path>,
    offline: bool,
    build: Build,
    toolchain: Option<&Override>,
    runtime: &mut Option<Version>,
) -> Result<(), Failures> {
    let path = path.unwrap_or(Path::new("."));
    let dir = std::path::absolute(path)
        .ok()
        .filter(|dir| dir.is_dir())
        .ok_or_else(|| {
            let message = format!("{} is not a directory", path.display());
            Failure::new("no-project", message)
        })?;
    if crate::html::is_for(&dir) {
        crate::html::check_to_run(&dir).map_err(|e| Failure::new("invalid-project", e))?;
        return Ok(());
    }
    let offline = offline || crate::pick::offline_from_env();
    let mods = crate::mods::resolve(&dir, offline, build, Purpose::Run)?;
    let requires = mods.requires?;
    // Nothing is installed to check a project: what it needs may be on another machine.
    let Some(picked) = crate::toolchain::installed_for(&dir, toolchain)? else {
        eprintln!(
            "note: no installed runtime works with the project, so what its mods require of one was not checked"
        );
        return Ok(());
    };
    *runtime = Some(picked.version.clone());
    let name = toolchain.map_or_else(|| picked.version.to_string(), ToString::to_string);
    crate::toolchain::check_requires(&requires, &picked, &name)?;
    if picked.contract().is_none() {
        return Err(crate::toolchain::needs_newer_rune(&picked, &name).into());
    }
    Ok(())
}
