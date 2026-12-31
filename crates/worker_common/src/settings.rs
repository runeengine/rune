//! [`Settings`]: what a Worker is told.

use registry_core::signin::WorkOsProvider;
use registry_core::surreal::{Credentials, Database, HttpDatabase};
use worker::{Env, Error, Result};

/// The variables and secrets of a Worker, which are the environment variables of the server it
/// runs. Both kinds are read the same way.
pub struct Settings<'a> {
    env: &'a Env,
    /// What the names start with, such as `RMOD_REGISTRY_`. It is left out in the methods.
    prefix: &'static str,
}

impl<'a> Settings<'a> {
    pub fn new(env: &'a Env, prefix: &'static str) -> Self {
        Self { env, prefix }
    }

    /// A setting. One that is empty is not set.
    pub fn optional(&self, name: &str) -> Option<String> {
        let value = self.env.var(&format!("{}{name}", self.prefix)).ok()?;
        Some(value.to_string()).filter(|value| !value.is_empty())
    }

    pub fn required(&self, name: &str) -> Result<String> {
        self.optional(name)
            .ok_or_else(|| Error::RustError(format!("{}{name} is not set", self.prefix)))
    }

    /// An error saying that the setting `name` is wrong.
    pub fn invalid(&self, name: &str, why: impl std::fmt::Display) -> Error {
        Error::RustError(format!("{}{name} is invalid: {why}", self.prefix))
    }

    /// The server's database, which is called `default` unless set otherwise. Nothing is sent to it
    /// yet.
    pub fn database(&self, default: &str) -> Result<Database> {
        let credentials = Credentials {
            username: self.required("DB_USERNAME")?,
            password: self.required("DB_PASSWORD")?,
        };
        let or = |name, default: &str| self.optional(name).unwrap_or_else(|| default.to_owned());
        let database = HttpDatabase::new(
            &self.required("DB")?,
            &or("DB_NAMESPACE", "registry"),
            &or("DB_DATABASE", default),
            credentials,
        );
        Ok(database.into())
    }

    /// Signing in with WorkOS, if it is set up.
    pub fn workos(&self) -> Option<WorkOsProvider> {
        let client_id = self.optional("WORKOS_CLIENT_ID")?;
        let api_key = self.optional("WORKOS_API_KEY")?;
        let mut provider = WorkOsProvider::from_credentials(api_key, client_id);
        if let Some(name) = self.optional("WORKOS_DISPLAY_NAME") {
            provider = provider.with_display_name(name);
        }
        if let Some(environment) = self.optional("WORKOS_ENVIRONMENT_CLIENT_ID") {
            provider = provider.with_environment_client_id(environment);
        }
        Some(provider)
    }
}
