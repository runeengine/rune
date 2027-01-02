mod check;
mod cli;
mod completions;
mod config;
mod config_file;
mod config_show;
mod editor;
mod failures;
mod html;
mod html_saves;
mod mods;
mod package_manager;
mod pick;
mod project;
mod requires;
mod rpak;
mod rpak_cache;
mod scenes;
mod template;
mod toolchain;
mod uninstall;

use clap::Parser;
use cli::{Cli, Commands, ConfigCommand, GlobalOptions, NewArgs, PackArgs, RunArgs, SelfCommand};
use mods::Build;
use rune_toolchain::{Launch, Override};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use template::Template;

/// The project directory or rpak `rune run` was given: `path`, relative to the current directory, or
/// the current directory itself.
fn project_dir(path: Option<&PathBuf>) -> Result<PathBuf, String> {
    let project_dir = match path {
        Some(path) => std::path::absolute(path)
            .map_err(|e| format!("invalid path {}: {e}", path.display()))?,
        None => {
            std::env::current_dir().map_err(|e| format!("failed to get current directory: {e}"))?
        }
    };
    if project_dir.is_dir() || (project_dir.is_file() && rpak::is_rpak(&project_dir)) {
        return Ok(project_dir);
    }
    Err(format!(
        "{} is not a directory or an rpak (.rpak)",
        project_dir.display()
    ))
}

fn run_command(global: &GlobalOptions, args: &RunArgs, toolchain: Option<&Override>) -> ExitCode {
    let project_dir = match project_dir(args.path.as_ref()) {
        Ok(project_dir) => project_dir,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    if !global.quiet {
        // What the project prints is on stdout, for other programs to read.
        eprintln!("Running: {}", project_dir.display());
    }

    let bundled = !project_dir.is_dir();
    let project_dir = if bundled {
        match rpak::unpack(&project_dir) {
            Ok(dir) => dir,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        project_dir
    };

    // Kept until it has run, so that `rune rpak` does not remove it meanwhile.
    let _in_use = match bundled
        .then(|| rpak_cache::in_use(&project_dir))
        .transpose()
    {
        Ok(lock) => lock,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    if html::is_for(&project_dir) {
        let source = match rpak_cache::hash(&project_dir).filter(|_| bundled) {
            Some(sha256) => html::Source::File { sha256 },
            None => html::Source::Directory,
        };
        return html_command(args, toolchain, &project_dir, &source);
    }

    let launch = Launch {
        project_dir,
        minimal: args.minimal,
        debug: global.debug > 0,
        args: args.args.clone(),
        mods: None,
    };
    let build = if args.no_build {
        Build::Never
    } else {
        Build::IfCargo
    };
    toolchain::run(toolchain, &launch, bundled, args.offline, build, args.web)
}

/// Runs the project in `project_dir`, a web export of another engine.
fn html_command(
    args: &RunArgs,
    toolchain: Option<&Override>,
    project_dir: &Path,
    source: &html::Source,
) -> ExitCode {
    // None of these could have an effect.
    let refused = if toolchain.is_some() {
        Some("+TOOLCHAIN")
    } else if args.minimal {
        Some("--minimal")
    } else if !args.args.is_empty() {
        Some("arguments after `--`")
    } else {
        None
    };
    let result = match refused {
        Some(option) => Err(format!(
            "a project for `{}` is a web export of another engine, and cannot be run with {option}",
            rpak_site::RUNTIME_NAME
        )),
        None => html::run(project_dir, source, args.web),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `bytes`, to be read.
fn size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    match bytes as f64 / 1000.0 {
        kb if kb < 1000.0 => format!("{kb:.1} kB"),
        kb => format!("{:.1} MB", kb / 1000.0),
    }
}

fn pack_command(global: &GlobalOptions, args: &PackArgs) -> ExitCode {
    let project_dir = args.path.as_deref().unwrap_or(Path::new("."));
    // What is packed is given to others, so an outdated component is not packed by itself.
    let build = if args.no_build {
        Build::Never
    } else {
        Build::Always
    };
    match rpak::pack(project_dir, args.output.as_deref(), args.offline, build) {
        Ok(packed) => {
            if !global.quiet {
                println!("packed {} ({})", packed.path.display(), size(packed.size));
                if !packed.excluded.is_empty() {
                    let total = packed.excluded.iter().map(|file| file.size).sum();
                    let files = match packed.excluded.len() {
                        1 => "1 file".to_owned(),
                        n => format!("{n} files"),
                    };
                    println!("left out of assets: {files} ({})", size(total));
                }
            }
            if global.debug > 0 {
                for file in &packed.excluded {
                    println!("  {} ({})", file.path, size(file.size));
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn config_command(global: &GlobalOptions, command: &ConfigCommand) -> ExitCode {
    let (module, project) = match command {
        ConfigCommand::New { module, project } => (module, project),
        ConfigCommand::Show {
            module,
            project,
            output,
        } => return config_show::command(module.as_deref(), project, *output),
    };
    let offline = project.offline || pick::offline_from_env();
    let project = project.project.as_deref().unwrap_or(Path::new("."));
    match config_file::new(project, module, offline) {
        Ok(path) => {
            if !global.quiet {
                println!("created {}", path.display());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Starts a project in `dir` with `create`, which is [`project::new`] or [`project::init`].
fn create_command(
    global: &GlobalOptions,
    dir: &Path,
    name: Option<&str>,
    create: project::Create,
) -> ExitCode {
    // A project can be started without a runtime, so not even an unreadable one stops it.
    let runtime = toolchain::newest().unwrap_or_else(|e| {
        eprintln!("warning: could not look for installed runtimes: {e}");
        None
    });
    match create(dir, name, runtime.as_ref()) {
        Ok(name) => {
            if !global.quiet {
                println!("created project `{name}` in {}", dir.display());
            }
            if runtime.is_none() {
                eprintln!(
                    "note: no runtime was found, so rune.toml does not say which Rune versions \
                     the project works with; install one with `rune toolchain install VERSION`"
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn new_command(global: &GlobalOptions, args: &NewArgs) -> ExitCode {
    let (dir, name) = (&args.path, args.name.as_deref());
    let Some(source) = &args.template else {
        return create_command(global, dir, name, project::new);
    };
    let template = Template {
        source,
        dir: args.dir.as_deref(),
        tag: args.tag.as_deref(),
    };
    match template::new(dir, name, &template, global.quiet) {
        Ok(name) => {
            if !global.quiet {
                println!("created project `{name}` in {}", dir.display());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Takes a leading `+TOOLCHAIN` out of `args` (after the program name), as rustup does.
fn take_toolchain(args: &mut Vec<OsString>) -> Result<Option<Override>, String> {
    let Some(arg) = args.get(1) else {
        return Ok(None);
    };
    let Some(toolchain) = arg.to_str().and_then(|arg| arg.strip_prefix('+')) else {
        return Ok(None);
    };
    let toolchain = toolchain.parse::<Override>().map_err(|e| e.to_string())?;
    args.remove(1);
    Ok(Some(toolchain))
}

pub fn main() -> ExitCode {
    let mut args: Vec<OsString> = std::env::args_os().collect();
    let toolchain = match take_toolchain(&mut args) {
        Ok(toolchain) => toolchain,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let cli = Cli::parse_from(args);

    match &cli.command {
        Commands::Run(args) => run_command(&cli.global, args, toolchain.as_ref()),
        Commands::Check(args) => check::command(args, toolchain.as_ref()),
        _ if toolchain.is_some() => {
            eprintln!("error: +TOOLCHAIN only applies to `rune run` and `rune check`");
            ExitCode::FAILURE
        }
        Commands::New(args) => new_command(&cli.global, args),
        Commands::Init(args) => create_command(
            &cli.global,
            args.path.as_deref().unwrap_or(Path::new(".")),
            args.name.as_deref(),
            project::init,
        ),
        Commands::Pack(args) => pack_command(&cli.global, args),
        Commands::Config(args) => config_command(&cli.global, &args.command),
        Commands::Rpak(args) => rpak_cache::command(&args.command),
        Commands::Scribe(args) => scribe::cli::run(args),
        Commands::Toolchain(args) => toolchain::command(&args.command),
        Commands::Completions(args) => completions::command(args.format),
        Commands::SelfCommand(args) => match args.command {
            SelfCommand::Uninstall {
                yes,
                keep_data,
                dry_run,
            } => uninstall::command(yes, keep_data, dry_run),
        },
    }
}
