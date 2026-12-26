//! API tokens for registries, kept in the Rune home directory by `scribe login`.

use crate::Error;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The tokens of the registries the user signed in to, by base URL (without a trailing `/`):
///
/// ```toml
/// [registries."https://mods.example.com"]
/// token = "rune_…"
/// ```
///
/// The file is only readable by its owner on Unix. Tokens are secrets: anyone who reads the
/// file can act as the user on those registries until the tokens are revoked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credentials {
    path: PathBuf,
    file: CredentialsFile,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct CredentialsFile {
    #[serde(default)]
    registries: BTreeMap<String, RegistryCredentials>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RegistryCredentials {
    token: String,
}

fn key(registry: &str) -> String {
    registry.trim_end_matches('/').to_owned()
}

impl Credentials {
    /// Reads the credentials at `path`. A missing file has none.
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, Error> {
        let path = path.into();
        let file = match std::fs::read_to_string(&path) {
            Ok(contents) => toml::from_str(&contents).map_err(|e| Error::Io {
                path: path.clone(),
                source: std::io::Error::new(std::io::ErrorKind::InvalidData, e),
            })?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => CredentialsFile::default(),
            Err(source) => return Err(Error::Io { path, source }),
        };
        Ok(Self { path, file })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The token for `registry`, if the user signed in to it.
    pub fn token(&self, registry: &str) -> Option<&str> {
        self.file
            .registries
            .get(&key(registry))
            .map(|r| r.token.as_str())
    }

    /// Sets the token for `registry`, in memory: [`save`](Self::save) writes it.
    pub fn set_token(&mut self, registry: &str, token: impl Into<String>) {
        self.file.registries.insert(
            key(registry),
            RegistryCredentials {
                token: token.into(),
            },
        );
    }

    /// Forgets the token for `registry`, in memory. Returns whether there was one.
    pub fn remove(&mut self, registry: &str) -> bool {
        self.file.registries.remove(&key(registry)).is_some()
    }

    /// Writes the credentials, replacing the file whole.
    pub fn save(&self) -> Result<(), Error> {
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| Error::Io { path, source }
        };
        let dir = self
            .path
            .parent()
            .expect("the credentials file is in a directory");
        std::fs::create_dir_all(dir).map_err(io(dir))?;
        let contents = toml::to_string(&self.file).expect("credentials serialize");
        let temp = self
            .path
            .with_extension(format!("tmp-{}", std::process::id()));
        write_private(&temp, contents.as_bytes()).map_err(io(&temp))?;
        std::fs::rename(&temp, &self.path).map_err(io(&self.path))
    }
}

/// Writes a file that only its owner can read, where the system supports it.
fn write_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_tokens_by_registry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("home/credentials.toml");
        let mut credentials = Credentials::load(&path).unwrap();
        assert_eq!(credentials.token("https://mods.example.com"), None);

        credentials.set_token("https://mods.example.com/", "rune_a");
        credentials.set_token("http://localhost:8080", "rune_b");
        credentials.save().unwrap();
        let mut loaded = Credentials::load(&path).unwrap();
        assert_eq!(loaded, credentials);
        assert_eq!(loaded.token("https://mods.example.com"), Some("rune_a"));

        assert!(loaded.remove("http://localhost:8080/"));
        assert!(!loaded.remove("http://localhost:8080"));
        loaded.save().unwrap();
        assert_eq!(
            Credentials::load(&path)
                .unwrap()
                .token("http://localhost:8080"),
            None
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
