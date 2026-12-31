//! The rmod registry server.
//!
//! ```sh
//! # Create an account and an API token (before starting the server when the database is
//! # embedded, since only one process can open it).
//! rmod_registry token create --login alice
//! # And one to manage scopes.
//! rmod_registry token create --login alice --scopes
//! # Serve the registry.
//! rmod_registry serve --listen 127.0.0.1:8080
//! ```
//!
//! Every option can also be set by environment variable (`RMOD_REGISTRY_*`).

use clap::{Args, Parser, Subcommand};
use registry_core::scopes::is_valid_name;
use registry_core::signin::{GitHubProvider, OidcProvider, WorkOsProvider};
use registry_core::surreal::{
    Credentials, Database, SurrealAccountStore, SurrealSiteStore, connect,
};
use registry_core::web::{AccountsServer, WebConfig};
use registry_core::{
    AccountStore, AccountsClient, FsBlobStore, Grant, HttpTransport, Identity, ReservedNames,
    SiteStore, TokenId, TokenKind, User, issue_token,
};
use rmod_registry::{Registry, SurrealPackageStore, router, router_with_accounts_server, surreal};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Server of the rmod registry, where mods are published"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Serve the registry
    Serve {
        #[command(flatten)]
        db: DbArgs,
        /// Address to listen on
        #[arg(long, env = "RMOD_REGISTRY_LISTEN", default_value = "127.0.0.1:8080")]
        listen: SocketAddr,
        /// Directory where archives are stored
        #[arg(
            long,
            env = "RMOD_REGISTRY_STORAGE",
            default_value = "rmod-registry/archives"
        )]
        storage: PathBuf,
        /// Largest archive accepted, in bytes
        #[arg(long, env = "RMOD_REGISTRY_MAX_UPLOAD", default_value_t = 64 * 1024 * 1024)]
        max_upload: usize,
        #[command(flatten)]
        names: NameArgs,
        #[command(flatten)]
        accounts: AccountsServerArgs,
        #[command(flatten)]
        signin: Box<SignInArgs>,
    },
    /// Bring the database's schema up to date, then exit. `serve` does so too when it starts;
    /// the registry on Cloudflare Workers does not
    Migrate {
        #[command(flatten)]
        db: DbArgs,
    },
    /// Manage accounts' API tokens. Not for a registry whose accounts an accounts server keeps, whose
    /// tokens are managed in the browser
    Token {
        /// Address of the accounts server, if one keeps the registry's accounts
        #[arg(
            long,
            env = "RMOD_REGISTRY_ACCOUNTS_SERVER",
            value_name = "URL",
            global = true
        )]
        accounts_server: Option<String>,
        #[command(subcommand)]
        command: TokenCommand,
    },
}

#[derive(Debug, Subcommand)]
enum TokenCommand {
    /// Create a token with every permission for a local account, creating the account if
    /// needed, and print it
    Create {
        #[command(flatten)]
        db: DbArgs,
        #[command(flatten)]
        names: NameArgs,
        /// Login of the account
        #[arg(long)]
        login: String,
        /// Label of the token, such as the machine using it
        #[arg(long, default_value = "cli")]
        name: String,
        /// Make a token to manage scopes, which no other token can, and which can do nothing else
        #[arg(long)]
        scopes: bool,
    },
    /// List tokens, without their secrets, which are not kept
    List {
        #[command(flatten)]
        db: DbArgs,
        /// Only those of this account
        #[arg(long)]
        login: Option<String>,
    },
    /// Revoke a token, which is refused from then on
    Revoke {
        #[command(flatten)]
        db: DbArgs,
        /// Login of the account the token belongs to
        #[arg(long)]
        login: String,
        /// Id of the token, as `token list` shows it
        id: String,
    },
}

/// The accounts server that keeps the registry's accounts and scopes, if it does not do so itself.
#[derive(Debug, Args)]
struct AccountsServerArgs {
    /// Address of the accounts server, such as `https://accounts.example.com`. People sign in there,
    /// and so do not need the providers here
    #[arg(
        long,
        env = "RMOD_REGISTRY_ACCOUNTS_SERVER",
        value_name = "URL",
        requires = "accounts_server_key",
        conflicts_with_all = ["workos_client_id", "github_client_id", "oidc_issuer"]
    )]
    accounts_server: Option<String>,
    /// Key that the accounts server knows this registry by. Pass it through the environment rather
    /// than as an option
    #[arg(
        long,
        env = "RMOD_REGISTRY_ACCOUNTS_SERVER_KEY",
        value_name = "KEY",
        hide_env_values = true,
        requires = "accounts_server"
    )]
    accounts_server_key: Option<String>,
    /// Name that the accounts server knows this registry by
    #[arg(
        long,
        env = "RMOD_REGISTRY_ACCOUNTS_SERVER_SITE",
        value_name = "NAME",
        default_value = "rmod"
    )]
    accounts_server_site: String,
}

/// How people sign in from a browser. Every provider is optional; without any, accounts
/// are only made with `token create`. Pass secrets through the environment rather than as
/// options, which other users of the machine can see.
#[derive(Debug, Args)]
struct SignInArgs {
    /// The registry's address as browsers reach it, such as `https://mods.example.com`.
    /// Providers send the browser back to `<URL>/auth/<provider>/callback`. Defaults to
    /// `http://<listen address>`.
    #[arg(long, env = "RMOD_REGISTRY_PUBLIC_URL", value_name = "URL")]
    public_url: Option<String>,
    /// Client id of a WorkOS application, to sign in with WorkOS AuthKit
    #[arg(
        long,
        env = "RMOD_REGISTRY_WORKOS_CLIENT_ID",
        requires = "workos_api_key"
    )]
    workos_client_id: Option<String>,
    /// API key of the WorkOS application
    #[arg(
        long,
        env = "RMOD_REGISTRY_WORKOS_API_KEY",
        hide_env_values = true,
        requires = "workos_client_id"
    )]
    workos_api_key: Option<String>,
    /// Client id of the WorkOS environment's default application, if `--workos-client-id` is
    /// another one. It names the environment in accounts, so that registries with different
    /// applications recognize the same person.
    #[arg(
        long,
        env = "RMOD_REGISTRY_WORKOS_ENVIRONMENT_CLIENT_ID",
        requires = "workos_client_id"
    )]
    workos_environment_client_id: Option<String>,
    /// Text of the WorkOS sign-in button
    #[arg(
        long,
        env = "RMOD_REGISTRY_WORKOS_DISPLAY_NAME",
        default_value = "WorkOS"
    )]
    workos_display_name: String,
    /// Client id of a GitHub OAuth app, to sign in with GitHub
    #[arg(
        long,
        env = "RMOD_REGISTRY_GITHUB_CLIENT_ID",
        requires = "github_client_secret"
    )]
    github_client_id: Option<String>,
    /// Client secret of the GitHub OAuth app
    #[arg(
        long,
        env = "RMOD_REGISTRY_GITHUB_CLIENT_SECRET",
        hide_env_values = true,
        requires = "github_client_id"
    )]
    github_client_secret: Option<String>,
    /// Issuer URL of an OpenID Connect provider (Keycloak, Authentik, Entra ID, Google, …)
    #[arg(long, env = "RMOD_REGISTRY_OIDC_ISSUER", requires_all = ["oidc_client_id", "oidc_client_secret"])]
    oidc_issuer: Option<String>,
    /// Client id at the OpenID Connect provider
    #[arg(long, env = "RMOD_REGISTRY_OIDC_CLIENT_ID", requires = "oidc_issuer")]
    oidc_client_id: Option<String>,
    /// Client secret at the OpenID Connect provider
    #[arg(
        long,
        env = "RMOD_REGISTRY_OIDC_CLIENT_SECRET",
        hide_env_values = true,
        requires = "oidc_issuer"
    )]
    oidc_client_secret: Option<String>,
    /// Text of the OpenID Connect sign-in button
    #[arg(
        long,
        env = "RMOD_REGISTRY_OIDC_DISPLAY_NAME",
        default_value = "single sign-on"
    )]
    oidc_display_name: String,
}

impl SignInArgs {
    /// The pages' configuration, for a registry listening on `listen`.
    async fn web_config(self, listen: SocketAddr) -> Result<WebConfig, BoxError> {
        let public_url = self
            .public_url
            .unwrap_or_else(|| format!("http://{listen}"));
        let mut config = WebConfig::new(public_url, "rmod registry")
            .with_search(rmod_registry::web::SEARCH_PATH);
        if let (Some(client_id), Some(api_key)) = (self.workos_client_id, self.workos_api_key) {
            let mut provider = WorkOsProvider::from_credentials(api_key, client_id)
                .with_display_name(self.workos_display_name);
            if let Some(environment) = self.workos_environment_client_id {
                provider = provider.with_environment_client_id(environment);
            }
            config = config.with_provider(provider);
        }
        if let (Some(client_id), Some(secret)) = (self.github_client_id, self.github_client_secret)
        {
            config = config.with_provider(GitHubProvider::new(client_id, secret));
        }
        if let (Some(issuer), Some(client_id), Some(secret)) = (
            self.oidc_issuer,
            self.oidc_client_id,
            self.oidc_client_secret,
        ) {
            let provider =
                OidcProvider::discover("oidc", self.oidc_display_name, &issuer, client_id, secret)
                    .await
                    .map_err(|e| format!("cannot use the OpenID Connect provider {issuer}: {e}"))?;
            config = config.with_provider(provider);
        }
        Ok(config)
    }
}

#[derive(Debug, Args)]
struct NameArgs {
    /// Names that no account or scope can be made with, separated by commas, besides `rmod`,
    /// `rmods`, `rpak` and `rpaks`
    #[arg(
        long,
        env = "RMOD_REGISTRY_RESERVED_NAMES",
        value_name = "NAMES",
        default_value_t
    )]
    reserved_names: ReservedNames,
}

#[derive(Debug, Args)]
struct DbArgs {
    /// Database endpoint: `ws://<host>` or `wss://<host>` (SurrealDB server) or, in builds with
    /// the feature `embedded`, `surrealkv://<dir>` (embedded) or `mem://` (in memory, lost on
    /// exit)
    #[arg(long, env = "RMOD_REGISTRY_DB")]
    #[cfg_attr(
        feature = "embedded",
        arg(default_value = "surrealkv://rmod-registry/db")
    )]
    db: String,
    /// Database namespace
    #[arg(long, env = "RMOD_REGISTRY_DB_NAMESPACE", default_value = "registry")]
    namespace: String,
    /// Database name
    #[arg(long, env = "RMOD_REGISTRY_DB_DATABASE", default_value = "rmod")]
    database: String,
    /// User of the database to sign in as (`DEFINE USER ... ON DATABASE`), on a SurrealDB server
    #[arg(
        long = "db-username",
        env = "RMOD_REGISTRY_DB_USERNAME",
        requires = "db_password"
    )]
    db_username: Option<String>,
    /// Password of the database's user
    #[arg(
        long = "db-password",
        env = "RMOD_REGISTRY_DB_PASSWORD",
        hide_env_values = true,
        requires = "db_username"
    )]
    db_password: Option<String>,
}

impl DbArgs {
    fn credentials(&self) -> Option<Credentials> {
        Some(Credentials {
            username: self.db_username.clone()?,
            password: self.db_password.clone()?,
        })
    }
}

/// Stack size of the threads that run the server.
///
/// SurrealDB's query engine recurses deeply, more so when built without optimizations, and
/// overflows the default stacks (1 MiB for the main thread on Windows, 2 MiB for others), so
/// everything runs on threads with this much instead.
const STACK_SIZE: usize = 16 * 1024 * 1024;

fn main() -> ExitCode {
    // Logs go to stderr, so that stdout only carries output such as a created token.
    // SurrealDB's own information messages are left out unless `RUST_LOG` asks for them.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,surrealdb=warn".into()),
        )
        .init();
    let cli = Cli::parse();
    let main = std::thread::Builder::new()
        .name("main".into())
        .stack_size(STACK_SIZE)
        .spawn(move || {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_stack_size(STACK_SIZE)
                .build()
                .map_err(BoxError::from)?
                .block_on(run(cli))
        })
        .expect("the main thread starts");
    match main
        .join()
        .unwrap_or_else(|_| Err("the server panicked".into()))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Connects to the database and brings its schema up to date.
async fn open(args: &DbArgs) -> Result<Database, BoxError> {
    let db = connect(
        &args.db,
        &args.namespace,
        &args.database,
        args.credentials(),
    )
    .await?;
    surreal::migrate(&db).await?;
    Ok(db)
}

/// Listens for signals to stop from now on. The future resolves on the first: Ctrl-C, or, on
/// Unix, the `SIGTERM` that service managers and container runtimes send.
#[cfg(unix)]
fn shutdown_signal() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

/// Listens for Ctrl-C from now on. The future resolves on the first.
#[cfg(windows)]
fn shutdown_signal() -> std::io::Result<impl Future<Output = ()>> {
    let mut ctrl_c = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        ctrl_c.recv().await;
    })
}

async fn user_named(accounts: &impl AccountStore, login: &str) -> Result<User, BoxError> {
    accounts
        .user_by_login(login)
        .await?
        .ok_or_else(|| format!("no account has the login `{login}`").into())
}

/// The registry on `db`, whose accounts are kept by `accounts`.
fn registry<A>(
    accounts: A,
    db: Database,
    storage: PathBuf,
) -> Registry<A, SurrealSiteStore, SurrealPackageStore, FsBlobStore> {
    Registry::new(
        accounts,
        SurrealSiteStore::new(db.clone()),
        SurrealPackageStore::new(db),
        FsBlobStore::new(storage),
    )
}

async fn run(cli: Cli) -> Result<(), BoxError> {
    match cli.command {
        Command::Serve {
            db,
            listen,
            storage,
            max_upload,
            names,
            accounts,
            signin,
        } => {
            // Before anything slow, so that a signal received while starting is not lost.
            let shutdown = shutdown_signal()?;
            let mut web = signin.web_config(listen).await?;
            let db = open(&db).await?;
            let listener = tokio::net::TcpListener::bind(listen).await?;
            // Not `listen`, whose port may be 0 for any free one.
            tracing::info!(
                "serving the rmod registry on http://{}",
                listener.local_addr()?
            );
            let app = if let (Some(url), Some(key)) =
                (accounts.accounts_server, accounts.accounts_server_key)
            {
                tracing::info!("the accounts are kept by {url}, where people sign in");
                let client = AccountsClient::new(HttpTransport::new(&url), key);
                web = web
                    .with_accounts_server(AccountsServer::new(url, accounts.accounts_server_site));
                let mut registry = registry(client, db, storage);
                registry.max_upload = max_upload;
                registry.web = web;
                router_with_accounts_server(Arc::new(registry))
            } else {
                if web.providers.is_empty() {
                    tracing::info!("no identity provider: accounts are made with `token create`");
                } else {
                    let names: Vec<&str> = web.providers.iter().map(|p| p.name()).collect();
                    tracing::info!(
                        "signing in at {}/login with {}",
                        web.public_url,
                        names.join(", ")
                    );
                }
                let mut registry = registry(SurrealAccountStore::new(db.clone()), db, storage);
                registry.max_upload = max_upload;
                registry.reserved_names = names.reserved_names;
                registry.web = web;
                router(Arc::new(registry))
            };
            axum::serve(listener, app)
                .with_graceful_shutdown(async {
                    shutdown.await;
                    tracing::info!("stopping once the requests in progress are answered");
                })
                .await?;
            Ok(())
        }
        Command::Migrate { db } => {
            open(&db).await?;
            eprintln!("The database's schema is up to date.");
            Ok(())
        }
        Command::Token {
            accounts_server: Some(url),
            ..
        } => Err(format!(
            "the accounts of this registry are kept by {url}: its tokens are managed in the \
             browser, at `/account` of the registry"
        )
        .into()),
        Command::Token {
            accounts_server: None,
            command:
                TokenCommand::Create {
                    db,
                    names,
                    login,
                    name,
                    scopes,
                },
        } => {
            if !is_valid_name(&login) {
                return Err(format!(
                    "login `{login}` must be 1 to 39 lowercase letters, digits and `-`"
                )
                .into());
            }
            let db = open(&db).await?;
            let accounts = SurrealAccountStore::new(db.clone());
            let site = SurrealSiteStore::new(db);
            // An account made before the name was reserved can still get tokens.
            if names.reserved_names.contains(&login)
                && accounts.user_by_login(&login).await?.is_none()
            {
                return Err(format!(
                    "the login `{login}` is reserved; `--reserved-names` sets which are, but for \
                     `rmod`, `rmods`, `rpak` and `rpaks`"
                )
                .into());
            }
            let now = jiff::Timestamp::now();
            // An account of this registry alone, which no identity provider vouches for.
            let identity = Identity {
                provider: Identity::local_provider(&accounts.instance_id().await?),
                subject: login.clone(),
            };
            let user = accounts.sign_in(identity, login, now).await?;
            let kind = match scopes {
                true => TokenKind::Account,
                false => TokenKind::Rmod,
            };
            let (_, secret) =
                issue_token(&site, &user.id, name, Grant::full(kind), now, None).await?;
            eprintln!(
                "Created a token for `{}`. It is shown only once:",
                user.login
            );
            println!("{}", secret.as_str());
            Ok(())
        }
        Command::Token {
            accounts_server: None,
            command: TokenCommand::List { db, login },
        } => {
            let db = open(&db).await?;
            let accounts = SurrealAccountStore::new(db.clone());
            let site = SurrealSiteStore::new(db);
            let users = match login {
                Some(login) => vec![user_named(&accounts, &login).await?],
                None => accounts.users().await?,
            };
            let time = |t: jiff::Timestamp| t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
            println!(
                "{:<32}  {:<20}  {:<7}  {:<20}  {:<20}  NAME",
                "ID", "LOGIN", "FOR", "CREATED", "LAST USED"
            );
            for user in users {
                for token in site.tokens(&user.id).await? {
                    println!(
                        "{:<32}  {:<20}  {:<7}  {:<20}  {:<20}  {}",
                        token.id.0,
                        user.login,
                        token.grant.kind.name(),
                        time(token.created_at),
                        token.last_used_at.map_or("never".to_owned(), time),
                        // Names are chosen by users: nothing in them may act on the terminal.
                        token.name.escape_debug()
                    );
                }
            }
            Ok(())
        }
        Command::Token {
            accounts_server: None,
            command: TokenCommand::Revoke { db, login, id },
        } => {
            let db = open(&db).await?;
            let accounts = SurrealAccountStore::new(db.clone());
            let site = SurrealSiteStore::new(db);
            let user = user_named(&accounts, &login).await?;
            if !site.revoke_token(&user.id, &TokenId(id.clone())).await? {
                return Err(format!("`{login}` has no token with the id `{id}`").into());
            }
            eprintln!("Revoked the token `{id}` of `{login}`.");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `ws://`, as builds without the feature `embedded` have no default.
    fn serve(args: &[&str]) -> Result<Cli, clap::Error> {
        let serve = ["rmod_registry", "serve", "--db", "ws://127.0.0.1:1"];
        Cli::try_parse_from(serve.iter().chain(args))
    }

    #[test]
    fn an_accounts_server_replaces_the_providers() {
        let server = [
            "--accounts-server",
            "https://accounts.test",
            "--accounts-server-key",
            "k",
        ];
        assert!(serve(&server).is_ok());
        assert!(serve(&server[..2]).is_err());
        assert!(serve(&server[2..]).is_err());
        let github = ["--github-client-id", "id", "--github-client-secret", "s"];
        assert!(serve(&github).is_ok());
        assert!(serve(&[&server[..], &github].concat()).is_err());
    }

    #[tokio::test]
    async fn tokens_of_other_accounts_are_not_managed_here() {
        let args =
            "rmod_registry token list --db ws://127.0.0.1:1 --accounts-server https://a.test";
        let error = run(Cli::parse_from(args.split(' '))).await.unwrap_err();
        assert!(error.to_string().contains("https://a.test"), "{error}");
    }
}
