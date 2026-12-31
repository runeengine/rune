//! The accounts server.
//!
//! ```sh
//! accounts_server serve --listen 127.0.0.1:8082
//! ```
//!
//! Every option can also be set by environment variable (`ACCOUNTS_SERVER_*`).

use accounts_server::{AccountsServer, Sites, router};
use clap::{Args, Parser, Subcommand};
use registry_core::ReservedNames;
use registry_core::signin::{GitHubProvider, OidcProvider, WorkOsProvider};
use registry_core::surreal::{
    COMPONENT, Credentials, Database, MIGRATIONS, SurrealAccountStore, SurrealSiteStore, connect,
    migrate,
};
use registry_core::web::WebConfig;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Server that keeps the accounts and scopes that several registries share"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Serve the accounts
    Serve {
        #[command(flatten)]
        db: DbArgs,
        /// Address to listen on
        #[arg(long, env = "ACCOUNTS_SERVER_LISTEN", default_value = "127.0.0.1:8082")]
        listen: SocketAddr,
        #[command(flatten)]
        sites: SiteArgs,
        #[command(flatten)]
        names: NameArgs,
        #[command(flatten)]
        signin: Box<SignInArgs>,
    },
    /// Bring the database's schema up to date, then exit. `serve` does so too when it starts
    Migrate {
        #[command(flatten)]
        db: DbArgs,
    },
}

/// How people sign in. Every provider is optional; without any, nobody can. Pass secrets through
/// the environment rather than as options, which other users of the machine can see.
#[derive(Debug, Args)]
struct SignInArgs {
    /// The server's address as browsers reach it, such as `https://accounts.example.com`.
    /// Providers send the browser back to `<URL>/auth/<provider>/callback`. Defaults to
    /// `http://<listen address>`.
    #[arg(long, env = "ACCOUNTS_SERVER_PUBLIC_URL", value_name = "URL")]
    public_url: Option<String>,
    /// Name of the server in the titles of its pages
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_SITE_NAME",
        value_name = "NAME",
        default_value = "accounts server"
    )]
    site_name: String,
    /// Client id of a WorkOS application, to sign in with WorkOS AuthKit
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_WORKOS_CLIENT_ID",
        requires = "workos_api_key"
    )]
    workos_client_id: Option<String>,
    /// API key of the WorkOS application
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_WORKOS_API_KEY",
        hide_env_values = true,
        requires = "workos_client_id"
    )]
    workos_api_key: Option<String>,
    /// Client id of the WorkOS environment's default application, if `--workos-client-id` is
    /// another one. It names the environment in accounts, so that servers with different
    /// applications recognize the same person.
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_WORKOS_ENVIRONMENT_CLIENT_ID",
        requires = "workos_client_id"
    )]
    workos_environment_client_id: Option<String>,
    /// Text of the WorkOS sign-in button
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_WORKOS_DISPLAY_NAME",
        default_value = "WorkOS"
    )]
    workos_display_name: String,
    /// Client id of a GitHub OAuth app, to sign in with GitHub
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_GITHUB_CLIENT_ID",
        requires = "github_client_secret"
    )]
    github_client_id: Option<String>,
    /// Client secret of the GitHub OAuth app
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_GITHUB_CLIENT_SECRET",
        hide_env_values = true,
        requires = "github_client_id"
    )]
    github_client_secret: Option<String>,
    /// Issuer URL of an OpenID Connect provider (Keycloak, Authentik, Entra ID, Google, …)
    #[arg(long, env = "ACCOUNTS_SERVER_OIDC_ISSUER", requires_all = ["oidc_client_id", "oidc_client_secret"])]
    oidc_issuer: Option<String>,
    /// Client id at the OpenID Connect provider
    #[arg(long, env = "ACCOUNTS_SERVER_OIDC_CLIENT_ID", requires = "oidc_issuer")]
    oidc_client_id: Option<String>,
    /// Client secret at the OpenID Connect provider
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_OIDC_CLIENT_SECRET",
        hide_env_values = true,
        requires = "oidc_issuer"
    )]
    oidc_client_secret: Option<String>,
    /// Text of the OpenID Connect sign-in button
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_OIDC_DISPLAY_NAME",
        default_value = "single sign-on"
    )]
    oidc_display_name: String,
}

impl SignInArgs {
    /// The pages' configuration, for a server listening on `listen`.
    async fn web_config(self, listen: SocketAddr) -> Result<WebConfig, BoxError> {
        let public_url = self
            .public_url
            .unwrap_or_else(|| format!("http://{listen}"));
        let mut config = WebConfig::new(public_url, self.site_name);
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
        env = "ACCOUNTS_SERVER_RESERVED_NAMES",
        value_name = "NAMES",
        default_value_t
    )]
    reserved_names: ReservedNames,
}

/// The sites that use the accounts, such as registries.
#[derive(Debug, Args)]
struct SiteArgs {
    /// Name and address of each site as browsers reach it, separated by commas, such as
    /// `rmod=https://mods.example.com,rpak=https://rpaks.example.com`
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_SITES",
        value_name = "NAME=URL,...",
        default_value = ""
    )]
    sites: String,
    /// Name and key of each site, separated by commas. Keys are random, of at least 32 characters.
    /// Pass them through the environment rather than as an option
    #[arg(
        long,
        env = "ACCOUNTS_SERVER_SITE_KEYS",
        value_name = "NAME=KEY,...",
        default_value = "",
        hide_env_values = true
    )]
    site_keys: String,
}

#[derive(Debug, Args)]
struct DbArgs {
    /// Database endpoint: `ws://<host>` or `wss://<host>` (SurrealDB server) or, in builds with
    /// the feature `embedded`, `surrealkv://<dir>` (embedded) or `mem://` (in memory, lost on
    /// exit)
    #[arg(long, env = "ACCOUNTS_SERVER_DB")]
    #[cfg_attr(
        feature = "embedded",
        arg(default_value = "surrealkv://accounts-server/db")
    )]
    db: String,
    /// Database namespace
    #[arg(long, env = "ACCOUNTS_SERVER_DB_NAMESPACE", default_value = "registry")]
    namespace: String,
    /// Database name
    #[arg(long, env = "ACCOUNTS_SERVER_DB_DATABASE", default_value = "accounts")]
    database: String,
    /// User of the database to sign in as (`DEFINE USER ... ON DATABASE`), on a SurrealDB server
    #[arg(
        long = "db-username",
        env = "ACCOUNTS_SERVER_DB_USERNAME",
        requires = "db_password"
    )]
    db_username: Option<String>,
    /// Password of the database's user
    #[arg(
        long = "db-password",
        env = "ACCOUNTS_SERVER_DB_PASSWORD",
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
    migrate(&db, COMPONENT, MIGRATIONS).await?;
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

async fn run(cli: Cli) -> Result<(), BoxError> {
    match cli.command {
        Command::Serve {
            db,
            listen,
            sites,
            names,
            signin,
        } => {
            // Before anything slow, so that a signal received while starting is not lost.
            let shutdown = shutdown_signal()?;
            let sites = Sites::parse(&sites.sites, &sites.site_keys)?;
            let web = signin.web_config(listen).await?;
            let db = open(&db).await?;
            let listener = tokio::net::TcpListener::bind(listen).await?;
            // Not `listen`, whose port may be 0 for any free one.
            tracing::info!("serving the accounts on http://{}", listener.local_addr()?);
            if web.providers.is_empty() {
                tracing::warn!("no identity provider: nobody can sign in");
            }
            let names_of_sites: Vec<&str> = sites.iter().map(|site| site.name.as_str()).collect();
            tracing::info!("sites: {}", names_of_sites.join(", "));
            let server = AccountsServer {
                accounts: SurrealAccountStore::new(db.clone()),
                site: SurrealSiteStore::new(db),
                web,
                reserved_names: names.reserved_names,
                sites,
            };
            axum::serve(listener, router(Arc::new(server)))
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
    }
}
