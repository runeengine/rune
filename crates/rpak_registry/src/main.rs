//! The rpak registry server.
//!
//! ```sh
//! rpak_registry serve --listen 127.0.0.1:8081
//! ```
//!
//! Every option can also be set by environment variable (`RPAK_REGISTRY_*`).

use clap::{Args, Parser, Subcommand};
use registry_core::ReservedNames;
use registry_core::signin::WorkOsProvider;
use registry_core::surreal::{
    COMPONENT, MIGRATIONS, SurrealAccountStore, SurrealSiteStore, connect, migrate,
};
use registry_core::web::WebConfig;
use rpak_registry::{Registry, router};
use std::net::SocketAddr;
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Debug, Parser)]
#[command(
    version,
    about = "Server of the rpak registry, where rpaks are published"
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
        #[arg(long, env = "RPAK_REGISTRY_LISTEN", default_value = "127.0.0.1:8081")]
        listen: SocketAddr,
        #[command(flatten)]
        signin: SignInArgs,
    },
}

/// How people sign in from a browser. Pass secrets through the environment rather than as
/// options, which other users of the machine can see.
#[derive(Debug, Args)]
struct SignInArgs {
    /// The registry's address as browsers reach it, such as `https://rpaks.example.com`.
    /// Providers send the browser back to `<URL>/auth/<provider>/callback`. Defaults to
    /// `http://<listen address>`.
    #[arg(long, env = "RPAK_REGISTRY_PUBLIC_URL", value_name = "URL")]
    public_url: Option<String>,
    /// Client id of a WorkOS application, to sign in with WorkOS AuthKit
    #[arg(
        long,
        env = "RPAK_REGISTRY_WORKOS_CLIENT_ID",
        requires = "workos_api_key"
    )]
    workos_client_id: Option<String>,
    /// API key of the WorkOS application
    #[arg(
        long,
        env = "RPAK_REGISTRY_WORKOS_API_KEY",
        hide_env_values = true,
        requires = "workos_client_id"
    )]
    workos_api_key: Option<String>,
    /// Client id of the WorkOS environment's default application, if `--workos-client-id` is
    /// another one. It names the environment in accounts, so that registries with different
    /// applications recognize the same person.
    #[arg(
        long,
        env = "RPAK_REGISTRY_WORKOS_ENVIRONMENT_CLIENT_ID",
        requires = "workos_client_id"
    )]
    workos_environment_client_id: Option<String>,
    /// Text of the WorkOS sign-in button
    #[arg(
        long,
        env = "RPAK_REGISTRY_WORKOS_DISPLAY_NAME",
        default_value = "WorkOS"
    )]
    workos_display_name: String,
}

impl SignInArgs {
    /// The pages' configuration, for a registry listening on `listen`.
    fn web_config(self, listen: SocketAddr) -> WebConfig {
        let public_url = self
            .public_url
            .clone()
            .unwrap_or_else(|| format!("http://{listen}"));
        let config = WebConfig::new(public_url, "rpak registry");
        match self.workos() {
            Some(provider) => config.with_provider(provider),
            None => config,
        }
    }

    fn workos(self) -> Option<WorkOsProvider> {
        let mut provider =
            WorkOsProvider::from_credentials(self.workos_api_key?, self.workos_client_id?)
                .with_display_name(self.workos_display_name);
        if let Some(environment) = self.workos_environment_client_id {
            provider = provider.with_environment_client_id(environment);
        }
        Some(provider)
    }
}

#[derive(Debug, Args)]
struct DbArgs {
    /// Database endpoint: `surrealkv://<dir>` (embedded), `ws://<host>` (SurrealDB server)
    /// or `mem://` (in memory, lost on exit)
    #[arg(
        long,
        env = "RPAK_REGISTRY_DB",
        default_value = "surrealkv://rpak-registry/db"
    )]
    db: String,
    /// Database namespace
    #[arg(long, env = "RPAK_REGISTRY_DB_NAMESPACE", default_value = "registry")]
    namespace: String,
    /// Database name
    #[arg(long, env = "RPAK_REGISTRY_DB_DATABASE", default_value = "rpak")]
    database: String,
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
    let Command::Serve { db, listen, signin } = cli.command;
    // Before anything slow, so that a signal received while starting is not lost.
    let shutdown = shutdown_signal()?;
    let web = signin.web_config(listen);
    let db = connect(&db.db, &db.namespace, &db.database, None).await?;
    migrate(&db, COMPONENT, MIGRATIONS).await?;
    let listener = tokio::net::TcpListener::bind(listen).await?;
    // Not `listen`, whose port may be 0 for any free one.
    tracing::info!(
        "serving the rpak registry on http://{}",
        listener.local_addr()?
    );
    if web.providers.is_empty() {
        tracing::warn!("no identity provider: nobody can sign in");
    } else {
        tracing::info!("signing in at {}/login", web.public_url);
    }
    let registry = Registry {
        accounts: SurrealAccountStore::new(db.clone()),
        site: SurrealSiteStore::new(db),
        web,
        reserved_names: ReservedNames::default(),
    };
    axum::serve(listener, router(Arc::new(registry)))
        .with_graceful_shutdown(async {
            shutdown.await;
            tracing::info!("stopping once the requests in progress are answered");
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signin(args: &[&str]) -> Result<SignInArgs, clap::Error> {
        let cli = Cli::try_parse_from(["rpak_registry", "serve"].iter().chain(args))?;
        let Command::Serve { signin, .. } = cli.command;
        Ok(signin)
    }

    #[test]
    fn workos_is_optional() {
        assert!(signin(&[]).unwrap().workos().is_none());
        assert!(signin(&["--workos-client-id", "client_rpak"]).is_err());
    }

    #[test]
    fn workos_environment_is_the_application_unless_told_otherwise() {
        let app = ["--workos-client-id", "client_rpak", "--workos-api-key", "k"];
        let provider = signin(&app).unwrap().workos().unwrap();
        assert_eq!(provider.provider_id(), "workos:client_rpak");

        let mut args = app.to_vec();
        args.extend(["--workos-environment-client-id", "client_default"]);
        let provider = signin(&args).unwrap().workos().unwrap();
        assert_eq!(provider.provider_id(), "workos:client_default");
    }
}
