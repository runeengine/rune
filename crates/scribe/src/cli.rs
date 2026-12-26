//! Command-line interface shared by the standalone `scribe` binary and `rune scribe`.

use crate::{Error, ModOrigin, RuneHome};
use clap::{Args, Subcommand};
use rune_manifest::Lockfile;
use semver::Version;
use std::path::PathBuf;
use std::process::ExitCode;

/// Environment variable giving the registry `install` downloads from.
pub const REGISTRY_ENV: &str = "RUNE_REGISTRY";

#[derive(Args)]
pub struct ScribeArgs {
    #[command(subcommand)]
    pub command: ScribeCommand,
}

#[derive(Subcommand)]
pub enum ScribeCommand {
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
    /// Manage the mod store shared by all projects (~/.rune/mods, or $RUNE_HOME/mods)
    #[command(subcommand)]
    Store(StoreCommand),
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
            ExitCode::FAILURE
        }
    }
}

fn run_command(command: &ScribeCommand) -> Result<(), Error> {
    match command {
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
                |url: &str| rmod_client::Client::new(url),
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
            let user = rmod_client::Client::new(registry)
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
