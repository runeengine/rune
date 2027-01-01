//! Command-line interface shared by the standalone `scribe` binary and `rune scribe`.

use crate::output::{Failure, Output};
use crate::{CreatedMod, Error, ModOrigin, RuneHome, browser};
use clap::{Args, Subcommand, ValueHint};
use rmod_api::{ErrorCode, Role, SearchQuery};
use rmod_client::Client;
use semver::Version;
use serde::Serialize;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Environment variable giving the registry that commands use when not told another.
pub const REGISTRY_ENV: &str = "RUNE_REGISTRY";

/// What the token that `login` gets from a registry allows.
const REGISTRY_PERMISSIONS: &str = "publish_new publish_update yank";

/// What a token to manage scopes allows.
const SCOPE_PERMISSIONS: &str = "manage_scopes";

/// How tokens that manage scopes start. Others are for a registry.
const ACCOUNT_TOKEN_PREFIX: &str = "account_";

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
        #[arg(value_hint = ValueHint::DirPath)]
        path: PathBuf,
        /// Name of the mod. Defaults to that of the directory
        #[arg(long)]
        name: Option<String>,
    },
    /// Start a mod, written in Rust, in a directory that is there, keeping its files
    Init {
        /// Directory of the mod. Defaults to the current directory
        #[arg(value_hint = ValueHint::DirPath)]
        path: Option<PathBuf>,
        /// Name of the mod. Defaults to that of the directory
        #[arg(long)]
        name: Option<String>,
    },
    /// Build a mod written in Rust, with Cargo, into the entry its rmod.toml names
    Build {
        /// Mod directory containing rmod.toml and Cargo.toml. Defaults to the current directory
        #[arg(value_hint = ValueHint::DirPath)]
        dir: Option<PathBuf>,
    },
    /// Resolve the mods declared in rune.toml, downloading those missing from the store
    Install {
        /// Project directory containing rune.toml. Defaults to the current directory.
        #[arg(long, value_name = "DIR", value_hint = ValueHint::DirPath)]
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
    /// Get an API token for a registry from the browser, and save it
    ///
    /// Without a terminal, such as in CI, the token is read from standard input, as with `--paste`.
    Login {
        /// Read a token from standard input. It is created on the account page of the registry, or
        /// of the server that keeps its accounts for one to manage scopes
        #[arg(long)]
        paste: bool,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Forget the API tokens saved for a registry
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
        #[arg(value_hint = ValueHint::DirPath)]
        dir: Option<PathBuf>,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Stop a published version from being picked by projects that do not have it yet. It can
    /// still be downloaded by those whose rune.lock names it
    Yank {
        /// Name of the mod, such as `@alice/physics`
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
    /// Manage scopes, which mods in a registry are named in, and who publishes the mods in them
    #[command(subcommand)]
    Scope(ScopeCommand),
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
        #[command(flatten)]
        output: Output,
    },
    /// Manage the mod store shared by all projects (~/.rune/mods, or $RUNE_HOME/mods)
    #[command(subcommand)]
    Store(StoreCommand),
}

#[derive(Subcommand)]
pub enum ScopeCommand {
    /// Create a scope, with yourself as its admin
    Create {
        /// The scope, such as `@alice`
        #[arg(value_parser = parse_scope)]
        scope: String,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// List the members of a scope
    List {
        /// The scope, such as `@alice`
        #[arg(value_parser = parse_scope)]
        scope: String,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Add accounts of the registry to a scope, to publish and yank its mods
    Add {
        /// The scope, such as `@alice`
        #[arg(value_parser = parse_scope)]
        scope: String,
        /// Logins of the accounts
        #[arg(required = true, value_name = "LOGIN")]
        logins: Vec<String>,
        /// Make them admins, who also add and remove members. Members can be made admins too
        #[arg(long)]
        admin: bool,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
    /// Remove accounts from a scope, which must keep at least one admin
    Remove {
        /// The scope, such as `@alice`
        #[arg(value_parser = parse_scope)]
        scope: String,
        /// Logins of the accounts
        #[arg(required = true, value_name = "LOGIN")]
        logins: Vec<String>,
        /// URL of the registry
        #[arg(long, value_name = "URL", env = REGISTRY_ENV)]
        registry: String,
    },
}

/// The scope `argument` names, without its `@`, which may be left out: some shells give it a
/// meaning of their own.
fn parse_scope(argument: &str) -> Result<String, String> {
    let scope = argument.strip_prefix('@').unwrap_or(argument);
    if rmod::is_valid_scope(scope) {
        Ok(scope.to_owned())
    } else {
        Err("scopes have 1 to 39 lowercase letters, digits and single `-`".to_owned())
    }
}

#[derive(Subcommand)]
pub enum StoreCommand {
    /// Print the location of the mod store
    Path,
    /// List the mods in the store
    List {
        #[command(flatten)]
        output: Output,
    },
    /// Copy a mod directory (rmod.toml and its entry) into the store
    Add {
        /// Mod directory containing rmod.toml
        #[arg(value_hint = ValueHint::DirPath)]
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
    match &args.command {
        ScribeCommand::Search {
            query,
            page,
            registry,
            output,
        } => {
            let found = search(query.as_deref(), *page, registry).map_err(Failure::from);
            return output.print(found, print_found);
        }
        ScribeCommand::Store(StoreCommand::List { output }) => {
            return output.print(stored().map_err(Failure::from), print_stored);
        }
        _ => {}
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
            if let (Some(registry), Error::NoAccountToken { .. }) =
                (changed_scopes(&args.command), &e)
            {
                eprintln!(
                    "note: create one there, and save it with `scribe login --registry {} --paste`",
                    registry.trim_end_matches('/')
                );
            }
            if let Some(note) = scope_note(&args.command, &e) {
                eprintln!("note: {note}");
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

/// How to make the scope of the mod that `command` could not publish for lack of one.
fn scope_note(command: &ScribeCommand, error: &Error) -> Option<String> {
    let (ScribeCommand::Publish { dir, .. }, Error::Registry(error)) = (command, error) else {
        return None;
    };
    // Publishing looks for nothing else.
    if error.code() != Some(ErrorCode::NotFound) {
        return None;
    }
    let dir = dir.as_deref().unwrap_or(Path::new("."));
    let manifest = rmod::Manifest::from_mod_dir(dir).ok()?;
    let scope = rmod::split_scope(&manifest.module.name).0?;
    Some(format!("create it with `scribe scope create @{scope}`"))
}

/// Says that `created` was made in `dir`, and what is left to do.
fn print_created(created: &CreatedMod, dir: &Path) {
    println!("Created mod `{}` in {}", created.name, dir.display());
    for file in &created.kept {
        let needs = match file.to_str() {
            Some("Cargo.toml") => {
                ", which needs `crate-type = [\"cdylib\"]` under [lib], and `rune_mod`"
            }
            Some("src/lib.rs") => ", which has to use `rune_mod::export!`",
            _ => "",
        };
        eprintln!("note: kept {}{needs}", file.display());
    }
    eprintln!(
        "note: build it with `scribe build`, and name its directory in a project's rune.toml"
    );
}

/// The registry whose scopes `command` changes, if it is such a command.
fn changed_scopes(command: &ScribeCommand) -> Option<&str> {
    match command {
        ScribeCommand::Scope(
            ScopeCommand::Create { registry, .. }
            | ScopeCommand::Add { registry, .. }
            | ScopeCommand::Remove { registry, .. },
        ) => Some(registry),
        _ => None,
    }
}

/// The registry `command` changes with the token `login` saved, if it is such a command.
fn changed_registry(command: &ScribeCommand) -> Option<&str> {
    match command {
        ScribeCommand::Publish { registry, .. } | ScribeCommand::Yank { registry, .. } => {
            Some(registry)
        }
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
            let manifest =
                rune_manifest::read_manifest(&project_dir).map_err(Error::ProjectManifest)?;
            let lock = rune_manifest::read_lockfile(&project_dir).map_err(Error::Lockfile)?;
            let installed = crate::install(
                &manifest,
                &project_dir,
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
                rune_manifest::write_lockfile(&project_dir, &installed.lockfile)
                    .map_err(Error::Lockfile)?;
                println!("Updated {}", rune_manifest::LOCK_FILE_NAME);
            }
            let mods = crate::resolve(&manifest, &project_dir, &store, Some(&installed.lockfile))?;
            let requirement =
                rune_manifest::project_versions(&manifest).map_err(Error::ProjectManifest)?;
            let incompatible = crate::incompatible_mods(requirement, &mods);
            if !incompatible.is_empty() {
                return Err(Error::Incompatible {
                    requirement: requirement.cloned(),
                    mods: incompatible,
                });
            }
            crate::publish::check_passed(&mods)?;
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
        ScribeCommand::Add { .. }
        | ScribeCommand::Search { .. }
        | ScribeCommand::Store(StoreCommand::List { .. }) => unreachable!("handled by `run`"),
        ScribeCommand::Login { paste, registry } => {
            let registry = registry.trim_end_matches('/');
            if *paste || !std::io::stdin().is_terminal() {
                paste_token(registry)
            } else {
                // Found out here, not in the browser, if there is no registry.
                Client::new(registry).info().map_err(Error::Registry)?;
                let token = browser::get_token(registry, REGISTRY_PERMISSIONS)?;
                save_token(registry, &token)
            }
        }
        ScribeCommand::Logout { registry } => logout(registry.trim_end_matches('/')),
        ScribeCommand::Publish { dir, registry } => {
            let dir = dir.clone().unwrap_or_else(|| PathBuf::from("."));
            let package = crate::store::read_mod_dir(dir)?;
            package
                .check_schemas(rune_manifest::CONFIG_KEYWORDS)
                .map_err(Error::Package)?;
            rune_manifest::check_runtime_table(&package.manifest().runtime)
                .map_err(Error::RuntimeTable)?;
            for warning in crate::publish::left_out(&package) {
                eprintln!("warning: {}", printable(&warning));
            }
            let client = signed_in_client(registry)?;
            for warning in crate::publish::check_dependencies(&package, &client)? {
                eprintln!("warning: {}", printable(&warning));
            }
            let published = client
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
        ScribeCommand::Scope(command) => run_scope(command),
        ScribeCommand::Store(command) => {
            let store = RuneHome::from_env()?.mod_store();
            match command {
                StoreCommand::Path => println!("{}", store.root().display()),
                StoreCommand::List { .. } => unreachable!("handled above"),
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

/// What a search found, on one of its pages.
#[derive(Serialize)]
struct Found {
    page: u32,
    /// Of mods, on all pages.
    total: u64,
    mods: Vec<FoundMod>,
}

#[derive(Serialize)]
struct FoundMod {
    name: String,
    version: Version,
    description: Option<String>,
}

fn search(query: Option<&str>, page: u32, registry: &str) -> Result<Found, Error> {
    let found = Client::new(registry)
        .search(&SearchQuery {
            q: query.map(str::to_owned),
            page: Some(page),
        })
        .map_err(Error::Registry)?;
    let mods = found.mods.into_iter().map(|hit| FoundMod {
        name: printable(&hit.name),
        version: hit.newest_version,
        description: hit
            .description
            .map(|text| printable(&text))
            .filter(|text| !text.is_empty()),
    });
    Ok(Found {
        page,
        total: found.total,
        mods: mods.collect(),
    })
}

fn print_found(found: &Found) {
    for module in &found.mods {
        match &module.description {
            Some(description) => println!("{} {} - {description}", module.name, module.version),
            None => println!("{} {}", module.name, module.version),
        }
    }
    // Apart from the list, which may be read by another program.
    let shown = found.mods.len() as u64;
    if found.total == 0 {
        eprintln!("No mods found");
    } else if shown < found.total {
        eprintln!(
            "Page {}: {shown} of {} mods; see others with `--page N`",
            found.page, found.total
        );
    }
}

/// The mods in the store.
#[derive(Serialize)]
struct Stored {
    dir: PathBuf,
    mods: Vec<StoredMod>,
}

#[derive(Serialize)]
struct StoredMod {
    name: String,
    version: Version,
    source: String,
}

fn stored() -> Result<Stored, Error> {
    let store = RuneHome::from_env()?.mod_store();
    let mods = store.list()?.into_iter().map(|module| StoredMod {
        name: module.name,
        version: module.version,
        source: module.source.to_string(),
    });
    Ok(Stored {
        mods: mods.collect(),
        dir: store.root().to_path_buf(),
    })
}

fn print_stored(stored: &Stored) {
    if stored.mods.is_empty() {
        println!("The store is empty: {}", stored.dir.display());
    }
    for module in &stored.mods {
        println!("{} {} ({})", module.name, module.version, module.source);
    }
}

/// Saves a token typed by the user, for `registry` or to manage the scopes of its accounts.
fn paste_token(registry: &str) -> Result<(), Error> {
    let accounts = Client::new(registry)
        .accounts_url()
        .map_err(Error::Registry)?;
    if accounts != registry {
        eprintln!("To manage scopes, create a token at {accounts}/account.");
    }
    eprintln!("Create a token at {registry}/account (sign in if asked), then paste it here:");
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
    let manages_scopes = token.starts_with(ACCOUNT_TOKEN_PREFIX);
    save_token(if manages_scopes { &accounts } else { registry }, token)
}

/// Saves `token` for `server`, once it is known to work there.
fn save_token(server: &str, token: &str) -> Result<(), Error> {
    let user = Client::new(server)
        .with_token(token)
        .me()
        .map_err(Error::Registry)?;
    let mut credentials = RuneHome::from_env()?.credentials()?;
    let purpose = if token.starts_with(ACCOUNT_TOKEN_PREFIX) {
        credentials.set_account_token(server, token);
        " to manage scopes"
    } else {
        credentials.set_token(server, token);
        ""
    };
    credentials.save()?;
    println!(
        "Logged in to {server} as {}{purpose}; the token is saved in {}",
        printable(&user.login),
        credentials.path().display()
    );
    Ok(())
}

/// Forgets the tokens saved for `registry`, and to manage the scopes of its accounts.
fn logout(registry: &str) -> Result<(), Error> {
    let mut credentials = RuneHome::from_env()?.credentials()?;
    let mut forgotten = Vec::new();
    if credentials.remove(registry) {
        forgotten.push(registry.to_owned());
    }
    if credentials.remove_account(registry) {
        forgotten.push(format!("managing scopes at {registry}"));
    }
    // Only then does it matter where the accounts are. Being offline does not stop the rest.
    if credentials.has_account_tokens() {
        match Client::new(registry).accounts_url() {
            Ok(accounts) => {
                if credentials.remove_account(&accounts) {
                    forgotten.push(format!("managing scopes at {accounts}"));
                }
            }
            Err(e) => eprintln!("warning: a token to manage scopes may be left: {e}"),
        }
    }
    if forgotten.is_empty() {
        println!("No token saved for {registry}");
        return Ok(());
    }
    credentials.save()?;
    println!(
        "Forgot the token for {}. Revoke it on the account page there if it may have leaked.",
        forgotten.join(", and for ")
    );
    Ok(())
}

/// Makes `change` with a client for the server that keeps the scopes of `registry`, and the token
/// saved to manage them. Without one that works, a person at a terminal gets one from the browser.
fn change_scopes(
    registry: &str,
    change: impl Fn(&Client) -> Result<(), rmod_client::Error>,
) -> Result<(), Error> {
    let server = Client::new(registry)
        .accounts_url()
        .map_err(Error::Registry)?;
    let change = |token: &str| change(&Client::new(&server).with_token(token));
    let credentials = RuneHome::from_env()?.credentials()?;
    if let Some(token) = credentials.account_token(&server) {
        match change(token) {
            // It has expired, or was revoked.
            Err(e) if e.code() == Some(ErrorCode::Unauthorized) => {}
            result => return result.map_err(Error::Registry),
        }
    }
    if !std::io::stdin().is_terminal() {
        return Err(Error::NoAccountToken { server });
    }
    eprintln!("Changing scopes needs a token of its own.");
    let token = browser::get_token(&server, SCOPE_PERMISSIONS)?;
    save_token(&server, &token)?;
    change(&token).map_err(Error::Registry)
}

fn run_scope(command: &ScopeCommand) -> Result<(), Error> {
    match command {
        ScopeCommand::Create { scope, registry } => {
            change_scopes(registry, |client| client.create_scope(scope))?;
            println!("Created @{scope}. Mods named `@{scope}/<name>` can now be published");
        }
        ScopeCommand::List { scope, registry } => {
            let found = Client::new(registry)
                .scope(scope)
                .map_err(Error::Registry)?
                .ok_or_else(|| Error::NoScope {
                    scope: scope.clone(),
                    registry: registry.trim_end_matches('/').to_owned(),
                })?;
            for member in found.members {
                let role = match member.role {
                    Role::Member => "",
                    Role::Admin => " (admin)",
                };
                println!("{}{role}", printable(&member.login));
            }
        }
        ScopeCommand::Add {
            scope,
            logins,
            admin,
            registry,
        } => {
            let (role, added) = match admin {
                true => (Role::Admin, "admins"),
                false => (Role::Member, "members"),
            };
            change_scopes(registry, |client| {
                client.add_members(scope, &as_strs(logins), role)
            })?;
            println!("Added {added} to @{scope}: {}", logins.join(", "));
        }
        ScopeCommand::Remove {
            scope,
            logins,
            registry,
        } => {
            change_scopes(registry, |client| {
                client.remove_members(scope, &as_strs(logins))
            })?;
            println!("Removed from @{scope}: {}", logins.join(", "));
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
    fn scopes_are_written_with_or_without_their_at() {
        assert_eq!(parse_scope("@alice").unwrap(), "alice");
        assert_eq!(parse_scope("alice").unwrap(), "alice");
        assert!(parse_scope("@@alice").is_err());
        assert!(parse_scope("@alice/physics").is_err());
    }

    #[test]
    fn text_from_registries_is_made_printable() {
        assert_eq!(printable("A mod.\n\tFor UIs"), "A mod. For UIs");
        assert_eq!(printable("\u{1b}[2Jgone\u{9b}2J"), "[2Jgone 2J");
    }
}
