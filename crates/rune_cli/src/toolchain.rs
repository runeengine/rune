//! `rune toolchain` and starting a project with a toolchain (`rune [+TOOLCHAIN] run`).

use crate::cli::ToolchainCommand;
use crate::config::Purpose;
use crate::mods::Build;
use rune_manifest::MANIFEST_FILE_NAME;
use rune_toolchain::{
    ARCHIVE_SIGNATURE_EXTENSION, Dist, EXIT_USAGE, Launch, Override, Request, Server, TARGET,
    Toolchain, Toolchains, TrustedKeys,
};
use semver::{Version, VersionReq};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

/// The executable that serves projects to a browser, in the toolchain directories that have it. It
/// is started by the same contract as the runtime (see [`Launch`]).
const WEB_SERVER: &str = "web/rune-web-server";

/// The toolchains under the Rune home directory.
fn toolchains() -> Result<Toolchains, scribe::Error> {
    Ok(Toolchains::new(
        scribe::RuneHome::from_env()?.toolchains_dir(),
    ))
}

pub fn command(command: &ToolchainCommand) -> ExitCode {
    match run_command(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run_command(command: &ToolchainCommand) -> Result<(), Box<dyn std::error::Error>> {
    let toolchains = toolchains()?;
    match command {
        ToolchainCommand::List => list(&toolchains)?,
        ToolchainCommand::Install {
            requirement,
            from,
            sig,
        } => match (requirement, from) {
            (_, Some(archive)) => install_from(&toolchains, archive, sig.as_deref())?,
            (Some(requirement), None) => install(&toolchains, requirement)?,
            (None, None) => unreachable!("clap requires a requirement or --from"),
        },
        ToolchainCommand::Link { name, dir } => {
            let toolchain = toolchains.link(name, dir)?;
            println!(
                "linked {name} -> {} (rune-rt {})",
                toolchain.dir.display(),
                toolchain.version
            );
            if toolchain.contract().is_none() {
                eprintln!("warning: this rune cannot start it; it needs a newer rune");
            }
        }
        ToolchainCommand::Unlink { name } => {
            if !toolchains.unlink(name)? {
                return Err(rune_toolchain::Error::UnknownLink(name.clone()).into());
            }
            println!("unlinked {name}");
        }
        ToolchainCommand::Remove { version } => {
            if !toolchains.remove(version)? {
                return Err(format!("toolchain {version} is not installed").into());
            }
            println!("removed {version}");
        }
        ToolchainCommand::Gc { dry_run } => gc(&toolchains, *dry_run)?,
    }
    Ok(())
}

/// Lists installed and linked toolchains, marking the one the project in the current
/// directory would run with, if there is one, and those the cached index marks yanked.
fn list(toolchains: &Toolchains) -> Result<(), Box<dyn std::error::Error>> {
    let installed = toolchains.list()?;
    let links = toolchains.links()?;
    let yanked = cached_yanked(toolchains);
    // `None` outside a project.
    let project = std::env::current_dir()
        .ok()
        .filter(|dir| dir.join(MANIFEST_FILE_NAME).is_file())
        .map(|dir| rune_manifest::read_manifest(&dir))
        .transpose()?;
    let (project, not_for_rune) = match project.as_ref().map(rune_manifest::project_versions) {
        Some(Ok(requirement)) => (Some(requirement.cloned()), None),
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    };
    let picked = match &project {
        Some(requirement) => toolchains.select(&Request {
            requirement: requirement.clone(),
            yanked: yanked.clone(),
            ..Default::default()
        })?,
        None => None,
    };

    if installed.is_empty() && links.is_empty() {
        println!("no toolchains installed or linked");
    }
    for toolchain in installed {
        let mut notes = Vec::new();
        if picked
            .as_ref()
            .is_some_and(|picked| picked.toolchain.version == toolchain.version)
        {
            notes.push("used by this project");
        }
        if yanked.contains(&toolchain.version) {
            notes.push("yanked");
        }
        if toolchain.contract().is_none() {
            notes.push("needs a newer rune");
        }
        if notes.is_empty() {
            println!("{}", toolchain.version);
        } else {
            println!("{} ({})", toolchain.version, notes.join(", "));
        }
    }
    for link in links {
        println!("{} -> {}", link.name, link.dir.display());
    }
    if let Some(requirement) = project
        && picked.is_none()
    {
        let wanted = requirement.map_or("any version".to_owned(), |req| req.to_string());
        println!("this project needs {wanted} (from {MANIFEST_FILE_NAME}): none is installed");
    }
    if let Some(e) = not_for_rune {
        println!("{e} (from {MANIFEST_FILE_NAME})");
    }
    Ok(())
}

/// The newest installed runtime, which `rune run` picks for a project that works with any.
pub fn newest() -> Result<Option<Version>, Box<dyn std::error::Error>> {
    let toolchains = toolchains()?;
    let selection = toolchains.select(&Request {
        yanked: cached_yanked(&toolchains),
        ..Default::default()
    })?;
    Ok(selection.map(|selection| selection.toolchain.version))
}

/// The releases the cached index marks yanked; none without one. Never downloads.
fn cached_yanked(toolchains: &Toolchains) -> BTreeSet<Version> {
    Dist::from_env()
        .ok()
        .and_then(|dist| dist.cached_index(toolchains))
        .map(|index| crate::pick::yanked(&index))
        .unwrap_or_default()
}

/// Removes the installed toolchains that no project run so far would pick, and forgets the
/// projects that no longer exist. With `dry_run`, only says what it would remove.
fn gc(toolchains: &Toolchains, dry_run: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut requirements = Vec::new();
    let mut gone = Vec::new();
    for project in toolchains.known_projects()? {
        if !project.dir.join(MANIFEST_FILE_NAME).is_file() {
            gone.push(project.dir);
            continue;
        }
        // The project's requirement as it is now, or else as it was when last run.
        let rune = match rune_manifest::read_manifest(&project.dir) {
            Ok(manifest) => match rune_manifest::project_versions(&manifest) {
                Ok(requirement) => requirement.cloned(),
                // It is for other runtimes now, and needs none of these.
                Err(_) => continue,
            },
            Err(e) => {
                eprintln!(
                    "warning: {e}; keeping what {} needed when last run",
                    project.dir.display()
                );
                project.rune
            }
        };
        requirements.push(rune);
    }
    // Without the index, no release is known to be yanked: each project keeps the newest
    // that matches.
    let yanked = cached_yanked(toolchains);
    let unused = toolchains.unused(requirements.iter().map(Option::as_ref), &yanked)?;

    for dir in &gone {
        let verb = if dry_run {
            "would forget"
        } else {
            "forgetting"
        };
        println!(
            "{verb} {}: it has no {MANIFEST_FILE_NAME} any more",
            dir.display()
        );
    }
    if !dry_run {
        toolchains.forget_projects(&gone)?;
    }
    if unused.is_empty() {
        println!("no toolchain to remove");
        return Ok(());
    }
    let mut failed = false;
    for toolchain in unused {
        let version = &toolchain.version;
        if dry_run {
            println!("would remove {version}");
            continue;
        }
        match toolchains.remove(version) {
            Ok(_) => println!("removed {version}"),
            Err(e) => {
                // Such as a runtime still running on Windows.
                eprintln!("error: {e}");
                failed = true;
            }
        }
    }
    if failed {
        return Err("some toolchains could not be removed".into());
    }
    Ok(())
}

/// Remembers that the project in `launch` was run, for `rune toolchain gc`. Running does not
/// depend on it, so a failure is only reported.
fn remember(toolchains: &Toolchains, launch: &Launch) {
    let Ok(manifest) = rune_manifest::read_manifest(&launch.project_dir) else {
        return;
    };
    let Ok(requirement) = rune_manifest::project_versions(&manifest) else {
        return;
    };
    if let Err(e) = toolchains.remember_project(&launch.project_dir, requirement) {
        eprintln!("warning: could not remember this project for `rune toolchain gc`: {e}");
    }
}

/// Installs the runtime archive at `archive`, checked by its signature at `signature`, or
/// else next to it (`<archive>.minisig`), without network access.
fn install_from(
    toolchains: &Toolchains,
    archive: &Path,
    signature: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let signature = signature.map_or_else(
        || {
            let mut path = archive.as_os_str().to_owned();
            path.push(format!(".{ARCHIVE_SIGNATURE_EXTENSION}"));
            PathBuf::from(path)
        },
        Path::to_path_buf,
    );
    let read = |path: &Path| {
        std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
    };
    let data = read(archive)?;
    let signature_data = read(&signature)?;
    let installation = toolchains.install_signed(
        &TrustedKeys::from_env()?,
        &data,
        &archive.display().to_string(),
        &signature_data,
        &signature.display().to_string(),
    )?;
    let toolchain = &installation.toolchain;
    if installation.already_installed {
        println!("{} is already installed", toolchain.version);
    } else {
        println!(
            "installed {} in {}",
            toolchain.version,
            toolchain.dir.display()
        );
    }
    if toolchain.contract().is_none() {
        eprintln!("warning: this rune cannot start it; it needs a newer rune");
    }
    Ok(())
}

/// Installs the newest runtime matching `requirement` from the distribution server.
fn install(
    toolchains: &Toolchains,
    requirement: &VersionReq,
) -> Result<(), Box<dyn std::error::Error>> {
    let dist = Dist::from_env()?;
    if let Server::Mirror(base) = dist.server() {
        println!("using mirror {base}");
    }
    // Always downloaded, and cached for `rune run` (see `pick`).
    let index = dist.index_cached(toolchains, Duration::ZERO)?.index;
    let Some((version, archive)) = index.select(requirement, TARGET) else {
        return Err(format!(
            "no released runtime matches {requirement} for {TARGET} that this rune can start"
        )
        .into());
    };
    if version.yanked {
        eprintln!("warning: {} is yanked", version.version);
    }
    if toolchains.get(&version.version)?.is_none() {
        println!(
            "downloading {} ({:.1} MB)",
            archive.file,
            archive.size as f64 / 1_000_000.0
        );
    }
    let installation = toolchains.install(&dist, version, archive)?;
    if installation.already_installed {
        println!("{} is already installed", version.version);
    } else {
        println!(
            "installed {} in {}",
            version.version,
            installation.toolchain.dir.display()
        );
    }
    Ok(())
}

/// The toolchain `toolchain` names, or `None` after reporting why there is none.
fn pick_named(toolchains: &Toolchains, toolchain: &Override) -> Result<Option<Toolchain>, String> {
    let request = Request {
        override_toolchain: Some(toolchain.clone()),
        ..Default::default()
    };
    match toolchains.select(&request).map_err(|e| e.to_string())? {
        Some(selection) => Ok(Some(selection.toolchain)),
        None => {
            eprintln!("error: no installed toolchain matches {toolchain}");
            eprintln!("install one with `rune toolchain install {toolchain}`");
            Ok(None)
        }
    }
}

/// Runs `launch` with the toolchain `toolchain` names, or else with the one the project's
/// `rune.toml` asks for (see [`crate::pick`]), as a separate process, and exits as it does.
/// The project's mods are resolved first, downloading missing ones, and given to the runtime
/// (see [`crate::mods`]); with `bundled`, for an unpacked rpak, they are the ones in it. `offline`
/// skips looking for a newer release and downloading mods. `build` is for the mods of a project
/// that is not bundled.
/// `web` starts the toolchain's [`WEB_SERVER`] instead of its runtime.
pub fn run(
    toolchain: Option<&Override>,
    launch: &Launch,
    bundled: bool,
    offline: bool,
    build: Build,
    web: bool,
) -> ExitCode {
    // Before picking a toolchain, so that a project that cannot run installs nothing.
    let offline = offline || crate::pick::offline_from_env();
    // Browsers get the project as an rpak.
    let purpose = if web { Purpose::Pack } else { Purpose::Run };
    let mods = if bundled {
        crate::rpak::mods(&launch.project_dir, purpose)
    } else {
        crate::mods::resolve(&launch.project_dir, offline, build, purpose)
    };
    let mods = match mods {
        Ok(mods) => mods,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let requires = match &mods.requires {
        Ok(requires) => requires.clone(),
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    // No runtime has any of it then, so none has to be picked, or downloaded, to know.
    if launch.minimal
        && let Some(e) = requires.missing(&[], "with --minimal")
    {
        eprintln!("error: {e}\nrun it without --minimal");
        return ExitCode::FAILURE;
    }
    let mod_list = if mods.is_empty() {
        None
    } else {
        match crate::mods::write_list(mods, &launch.project_dir) {
            Ok(path) => Some(path),
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        }
    };
    let launch = Launch {
        mods: mod_list,
        ..launch.clone()
    };
    let launch = &launch;

    let picked = toolchains()
        .map_err(|e| e.to_string())
        .and_then(|toolchains| {
            remember(&toolchains, launch);
            match toolchain {
                Some(toolchain) => pick_named(&toolchains, toolchain),
                None => crate::pick::pick(&toolchains, launch, offline),
            }
        });
    let picked = match picked {
        Ok(Some(picked)) => picked,
        Ok(None) => return ExitCode::FAILURE,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let name = match toolchain {
        Some(toolchain) => toolchain.to_string(),
        None => picked.version.to_string(),
    };
    let mut picked = picked;
    if web {
        let executable = format!("{WEB_SERVER}{}", std::env::consts::EXE_SUFFIX);
        picked.executable = picked.dir.join(executable);
        if !picked.executable.is_file() {
            eprintln!(
                "error: toolchain {name} cannot run projects in a browser: {} does not exist",
                picked.executable.display()
            );
            return ExitCode::FAILURE;
        }
    }
    // The web runtime of a toolchain is built with the same features.
    if !launch.minimal
        && let Some(e) = requires.missing(
            &picked.features,
            &format!("with toolchain {name} (rune-rt {})", picked.version),
        )
    {
        eprintln!("error: {e}");
        return ExitCode::FAILURE;
    }
    let Some(mut command) = picked.command(launch) else {
        eprintln!(
            "error: toolchain {name} (rune-rt {}) needs a newer rune to start it",
            picked.version
        );
        return ExitCode::FAILURE;
    };
    match command.status() {
        Ok(status) => match status.code() {
            Some(0) => ExitCode::SUCCESS,
            Some(code) if code == i32::from(EXIT_USAGE) => {
                eprintln!("error: toolchain {name} did not understand how rune started it");
                ExitCode::FAILURE
            }
            // The runtime has reported what went wrong.
            _ => ExitCode::FAILURE,
        },
        Err(e) => {
            eprintln!(
                "error: failed to start {}: {e}",
                picked.executable.display()
            );
            ExitCode::FAILURE
        }
    }
}
