//! Command-line interface shared by the standalone `scribe` binary and `rune scribe`.

use crate::{CreatedMod, Error, ModOrigin, RuneHome};
use clap::{Args, Subcommand};
use rmod_api::{ErrorCode, SearchQuery};
use rmod_client::Client;
use rune_manifest::Lockfile;
use semver::Version;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Environment variable giving the registry that commands use when not told another.
pub const REGISTRY_ENV: &str = "RUNE_REGISTRY";

#[derive(Args)]
pub struct ScribeArgs {
    #[command(subcommand)]
    pub command: ScribeCommand,
}

#[derive(Subcommand)]
pub enum ScribeCommand {
    /// Start a mod, written in Rust, in a new directory
    New {
        /// Directory to make
        path: PathBuf,
        /// Name of the mod. Defaults to that of the directory
        #[arg(long)]
        name: Option<String>,
    },
    /// Start a mod, written in Rust, in a directory that is there, keeping its files
    Init {
        /// Directory of the mod. Defaults to the current directory
        path: Option<PathBuf>,
        /// Name of the mod. Defaults to that of the directory
        #[arg(long)]
        name: Option<String>,
    },
    /// Build a mod written in Rust, with Cargo, into the entry its rmod.toml names
    Build {
        /// Mod directory containing rmod.toml and Cargo.toml. Defaults to the current directory
        dir: Option<PathBuf>,
    },
    /// Resolve the mods declared in rune.toml, downloading those missing from the store
    Install {
        /// Project directory containing rune.toml. Defaults to the current directory.
        #[arg(long, value_name = "DIR")]
        project: Option<PathBuf>,
        /// URL of the rmod registry to download missing mods from. Without one, mods must
        /// already be in the store.
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: Option<String>,
    },
    /// Add a mod to rune.toml
    Add {
        /// Name of the mod to add
        name: String,
    },
    /// Save an API token for a registry, created on its account page
    Login {
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Forget the API token saved for a registry
    Logout {
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Publish a built mod to a registry, for good: a version can be yanked, but not replaced
    /// or deleted
    Publish {
        /// Mod directory containing rmod.toml and its entry, already built. Defaults to the
        /// current directory.
        dir: Option<PathBuf>,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Stop a published version from being picked by projects that do not have it yet. It can
    /// still be downloaded by those whose rune.lock names it
    Yank {
        /// Name of the mod
        name: String,
        /// Version to yank
        version: Version,
        /// Let a yanked version be picked again
        #[arg(long)]
        undo: bool,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Manage who may publish, yank and choose the owners of a mod
    #[command(subcommand)]
    Owner(OwnerCommand),
    /// Search the mods of a registry by name
    Search {
        /// Part of the name. Lists every mod when left out.
        query: Option<String>,
        /// Page of the results, from 1
        #[arg(long, value_name = "N", default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
        page: u32,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Manage the mod store shared by all projects (~/.rune/mods, or $RUNE_HOME/mods)
    #[command(subcommand)]
    Store(StoreCommand),
}

#[derive(Subcommand)]
pub enum OwnerCommand {
    /// List the owners of a mod
    List {
        /// Name of the mod
        name: String,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Make accounts of the registry owners of a mod
    Add {
        /// Name of the mod
        name: String,
        /// Logins of the accounts
        #[arg(required = true, value_name = "LOGIN")]
        logins: Vec<String>,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Remove owners of a mod, which must keep at least one
    Remove {
        /// Name of the mod
        name: String,
        /// Logins of the accounts
        #[arg(required = true, value_name = "LOGIN")]
        logins: Vec<String>,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
}

#[derive(Subcommand)]
pub enum StoreCommand {
    /// Print the location of the mod store
    Path,
    /// List the mods in the store
    List,
    /// Copy a mod directory (rmod.toml and its entry) into the store
    Add {
        /// Mod directory containing rmod.toml
        dir: PathBuf,
        /// Replace the version if it is already in the store
        #[arg(long)]
        force: bool,
    },
    /// Remove a version of a mod from the store
    Remove {
        /// Name of the mod
        name: String,
        /// Version to remove
        version: Version,
    },
}

/// Runs a scribe command.
pub fn run(args: &ScribeArgs) -> ExitCode {
    if let ScribeCommand::Add { .. } = args.command {
        eprintln!("error: `add` is not implemented yet");
        return ExitCode::FAILURE;
    }
    match run_command(&args.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            let offline = matches!(&args.command, ScribeCommand::Install { registry: None, .. });
            if offline && matches!(e, Error::Unresolved(_)) {
                eprintln!(
                    "note: to download missing mods, pass `--registry <URL>` or set \
                     {REGISTRY_ENV}; to use a local build, add it with `scribe store add <DIR>`"
                );
            }
            if let (Some(registry), Error::Registry(e)) = (changed_registry(&args.command), &e)
                && (matches!(e, rmod_client::Error::NoToken)
                    || e.code() == Some(ErrorCode::Unauthorized))
            {
                eprintln!(
                    "note: save a token with `scribe login --registry {}`",
                    registry.trim_end_matches('/')
                );
            }
            if let Some(note) = note(&args.command, &e) {
                eprintln!("note: {note}");
            }
            ExitCode::FAILURE
        }
    }
}

/// What to do about `error`, which `command` failed with, when it is about making or building a
/// mod.
fn note(command: &ScribeCommand, error: &Error) -> Option<&'static str> {
    use ScribeCommand::{Init, New, Publish, Store};
    match (command, error) {
        (New { .. } | Init { .. }, Error::InvalidName(_)) => Some(
            "names of mods have only lowercase letters, digits, `_` and `-`, after a scope if they \
             have one (`@scope/name`); give one with `--name`",
        ),
        (New { .. }, Error::AlreadyExists { .. }) => {
            Some("to start a mod in a directory that is there, use `scribe init`")
        }
        (Publish { .. } | Store(StoreCommand::Add { .. }), Error::MissingEntry { .. }) => {
            Some("build the mod first, with `scribe build` if it is written in Rust")
        }
        _ => None,
    }
}

/// Says that `created` was made in `dir`, and what is left to do.
fn print_created(created: &CreatedMod, dir: &Path) {
    println!("Created mod `{}` in {}", created.name, dir.display());
    for file in &created.kept {
        let needs = match file.to_str() {
            Some("Cargo.toml") => {
                ", which needs `crate-type = [\"cdylib\"]` under [lib], and `wit-bindgen`"
            }
            Some("src/lib.rs") => ", which has to export what wit/world.wit says",
            _ => "",
        };
        eprintln!("note: kept {}{needs}", file.display());
    }
    eprintln!(
        "note: build it with `scribe build`, and name its directory in a project's rune.toml"
    );
}

/// The registry `command` changes with the token `login` saved, if it is such a command.
fn changed_registry(command: &ScribeCommand) -> Option<&str> {
    match command {
        ScribeCommand::Publish { registry, .. }
        | ScribeCommand::Yank { registry, .. }
        | ScribeCommand::Owner(
            OwnerCommand::Add { registry, .. } | OwnerCommand::Remove { registry, .. },
        ) => Some(registry),
        _ => None,
    }
}

/// A client for `registry` with the token `login` saved for it, or without one if there is
/// none: requests that need it then fail before anything is sent.
fn signed_in_client(registry: &str) -> Result<Client, Error> {
    let client = Client::new(registry);
    let credentials = RuneHome::from_env()?.credentials()?;
    Ok(match credentials.token(registry) {
        Some(token) => client.with_token(token),
        None => client,
    })
}

/// `text` from a registry on one line, without control characters, so that it cannot send
/// escape sequences to the terminal.
fn printable(text: &str) -> String {
    let text = text.replace(|c: char| c.is_control(), " ");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn run_command(command: &ScribeCommand) -> Result<(), Error> {
    match command {
        ScribeCommand::New { path, name } => {
            print_created(&crate::new_mod(path, name.as_deref())?, path);
            Ok(())
        }
        ScribeCommand::Init { path, name } => {
            let path = path.as_deref().unwrap_or(Path::new("."));
            print_created(&crate::init_mod(path, name.as_deref())?, path);
            Ok(())
        }
        ScribeCommand::Build { dir } => {
            let entry = crate::build_mod(dir.as_deref().unwrap_or(Path::new(".")), false)?;
            println!("Built {}", entry.display());
            Ok(())
        }
        ScribeCommand::Install { project, registry } => {
            let project_dir = project.clone().unwrap_or_else(|| PathBuf::from("."));
            let store = RuneHome::from_env()?.mod_store();
            let manifest = rune_manifest::Manifest::from_project_dir(&project_dir)
                .map_err(Error::ProjectManifest)?;
            let lock = Lockfile::from_project_dir(&project_dir).map_err(Error::Lockfile)?;
            let installed = crate::install(
                &manifest,
                lock.as_ref(),
                &store,
                registry.as_deref(),
                |url: &str| Client::new(url),
            )?;
            for module in &installed.downloaded {
                println!(
                    "Downloaded {} {} from {}",
                    module.name, module.version, module.source
                );
            }
            if lock.as_ref() != Some(&installed.lockfile) {
                installed
                    .lockfile
                    .write_to_project_dir(&project_dir)
                    .map_err(Error::Lockfile)?;
                println!("Updated {}", rune_manifest::LOCK_FILE_NAME);
            }
            let mods = crate::resolve(&manifest, &project_dir, &store, Some(&installed.lockfile))?;
            let requirement = manifest.project.rune.as_ref();
            let incompatible = crate::incompatible_mods(requirement, &mods);
            if !incompatible.is_empty() {
                return Err(Error::Incompatible {
                    requirement: requirement.cloned(),
                    mods: incompatible,
                });
            }
            if mods.is_empty() {
                println!("No mods declared");
            }
            for module in mods {
                let origin = match module.origin {
                    ModOrigin::Path => "path",
                    ModOrigin::Store => "store",
                };
                println!(
                    "{} {} ({origin}) {}",
                    module.name,
                    module.version,
                    module.dir.display()
                );
            }
            Ok(())
        }
        ScribeCommand::Add { .. } => unreachable!("handled by `run`"),
        ScribeCommand::Login { registry } => {
            let registry = registry.trim_end_matches('/');
            eprintln!(
                "Create a token at {registry}/account (sign in if asked), then paste it here:"
            );
            let mut line = String::new();
            std::io::stdin()
                .read_line(&mut line)
                .map_err(|source| Error::Io {
                    path: PathBuf::from("<stdin>"),
                    source,
                })?;
            let token = line.trim();
            if token.is_empty() {
                return Err(Error::Registry(rmod_client::Error::NoToken));
            }
            // Check the token before saving it.
            let user = Client::new(registry)
                .with_token(token)
                .me()
                .map_err(Error::Registry)?;
            let mut credentials = RuneHome::from_env()?.credentials()?;
            credentials.set_token(registry, token);
            credentials.save()?;
            println!(
                "Logged in to {registry} as {}; the token is saved in {}",
                user.login,
                credentials.path().display()
            );
            Ok(())
        }
        ScribeCommand::Logout { registry } => {
            let mut credentials = RuneHome::from_env()?.credentials()?;
            if credentials.remove(registry) {
                credentials.save()?;
                println!(
                    "Forgot the token for {}. Revoke it on the registry's account page if it \
                     may have leaked.",
                    registry.trim_end_matches('/')
                );
            } else {
                println!("No token saved for {}", registry.trim_end_matches('/'));
            }
            Ok(())
        }
        ScribeCommand::Publish { dir, registry } => {
            let dir = dir.clone().unwrap_or_else(|| PathBuf::from("."));
            let package = crate::store::read_mod_dir(dir)?;
            let published = signed_in_client(registry)?
                .publish(&package.to_archive())
                .map_err(Error::Registry)?;
            println!(
                "Published {} {} to {}",
                printable(&published.name),
                published.version,
                registry.trim_end_matches('/')
            );
            Ok(())
        }
        ScribeCommand::Yank {
            name,
            version,
            undo,
            registry,
        } => {
            let client = signed_in_client(registry)?;
            if *undo {
                client.unyank(name, version).map_err(Error::Registry)?;
                println!("Unyanked {name} {version}");
            } else {
                client.yank(name, version).map_err(Error::Registry)?;
                println!("Yanked {name} {version}");
            }
            Ok(())
        }
        ScribeCommand::Owner(command) => run_owner(command),
        ScribeCommand::Search {
            query,
            page,
            registry,
        } => {
            let found = Client::new(registry)
                .search(&SearchQuery {
                    q: query.clone(),
                    page: Some(*page),
                })
                .map_err(Error::Registry)?;
            for hit in &found.mods {
                let name = printable(&hit.name);
                match hit.description.as_deref().map(printable) {
                    Some(description) if !description.is_empty() => {
                        println!("{name} {} - {description}", hit.newest_version);
                    }
                    _ => println!("{name} {}", hit.newest_version),
                }
            }
            // Apart from the list, which may be read by another program.
            let shown = found.mods.len() as u64;
            if found.total == 0 {
                eprintln!("No mods found");
            } else if shown < found.total {
                eprintln!(
                    "Page {page}: {shown} of {} mods; see others with `--page N`",
                    found.total
                );
            }
            Ok(())
        }
        ScribeCommand::Store(command) => {
            let store = RuneHome::from_env()?.mod_store();
            match command {
                StoreCommand::Path => println!("{}", store.root().display()),
                StoreCommand::List => {
                    let mods = store.list()?;
                    if mods.is_empty() {
                        println!("The store is empty: {}", store.root().display());
                    }
                    for module in mods {
                        println!("{} {} ({})", module.name, module.version, module.source);
                    }
                }
                StoreCommand::Add { dir, force } => {
                    let module = store.add(dir, *force)?;
                    println!(
                        "Added {} {} to {}",
                        module.name,
                        module.version,
                        module.dir.display()
                    );
                }
                StoreCommand::Remove { name, version } => {
                    store.remove(name, version)?;
                    println!("Removed {name} {version}");
                }
            }
            Ok(())
        }
    }
}

fn run_owner(command: &OwnerCommand) -> Result<(), Error> {
    match command {
        OwnerCommand::List { name, registry } => {
            let owners = Client::new(registry)
                .owners(name)
                .map_err(Error::Registry)?
                .ok_or_else(|| Error::NotPublished {
                    name: name.clone(),
                    registry: registry.trim_end_matches('/').to_owned(),
                })?;
            for user in owners.users {
                println!("{}", printable(&user.login));
            }
        }
        OwnerCommand::Add {
            name,
            logins,
            registry,
        } => {
            signed_in_client(registry)?
                .add_owners(name, &as_strs(logins))
                .map_err(Error::Registry)?;
            println!("{name} is now also owned by {}", logins.join(", "));
        }
        OwnerCommand::Remove {
            name,
            logins,
            registry,
        } => {
            signed_in_client(registry)?
                .remove_owners(name, &as_strs(logins))
                .map_err(Error::Registry)?;
            println!("{name} is no longer owned by {}", logins.join(", "));
        }
    }
    Ok(())
}

fn as_strs(strings: &[String]) -> Vec<&str> {
    strings.iter().map(String::as_str).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_registries_is_made_printable() {
        assert_eq!(printable("A mod.\n\tFor UIs"), "A mod. For UIs");
        assert_eq!(printable("\u{1b}[2Jgone\u{9b}2J"), "[2Jgone 2J");
    }
}
