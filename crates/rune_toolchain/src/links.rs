//! Toolchains linked from local builds.

use crate::{Error, METADATA_ARG, Toolchain, Toolchains};
use semver::VersionReq;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Directory of the links, inside the toolchains directory. Its name is not a version, so
/// it is never taken for an installed toolchain.
const LINKS_DIR: &str = "links";

/// File name of the runtime executable in a linked directory, without the platform's
/// executable suffix.
pub const RUNTIME_NAME: &str = "rune-rt";

/// Contents of `links/<name>.toml`.
#[derive(Serialize, Deserialize)]
struct LinkFile {
    path: PathBuf,
}

/// A linked toolchain, as recorded: a name for a directory holding a `rune-rt` build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub name: String,
    pub dir: PathBuf,
}

/// Whether `name` can name a link: a lowercase ASCII letter, then lowercase letters, digits,
/// `_` and `-`, and not something that reads as a version requirement (such as `x`), so that
/// `rune +<toolchain>` is never ambiguous.
pub fn is_valid_link_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        && VersionReq::parse(name).is_err()
}

impl Toolchains {
    fn links_dir(&self) -> PathBuf {
        self.root().join(LINKS_DIR)
    }

    fn link_path(&self, name: &str) -> PathBuf {
        self.links_dir().join(format!("{name}.toml"))
    }

    /// Links `name` to the local build in `dir`, which must hold a `rune-rt` executable
    /// that describes itself. A link of the same name is replaced.
    ///
    /// The directory is not copied: the link follows it as it is rebuilt.
    pub fn link(&self, name: &str, dir: impl AsRef<Path>) -> Result<Toolchain, Error> {
        if !is_valid_link_name(name) {
            return Err(Error::InvalidLinkName(name.to_owned()));
        }
        let dir = dir.as_ref();
        let dir = std::path::absolute(dir).map_err(|source| Error::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let toolchain = describe(name, &dir)?;

        let links_dir = self.links_dir();
        std::fs::create_dir_all(&links_dir).map_err(|source| Error::Io {
            path: links_dir,
            source,
        })?;
        let path = self.link_path(name);
        let contents = toml::to_string(&LinkFile { path: dir }).expect("links serialize to TOML");
        std::fs::write(&path, contents).map_err(|source| Error::Io { path, source })?;
        Ok(toolchain)
    }

    /// Removes the link `name`, leaving the build it points to alone. Returns whether it
    /// existed.
    pub fn unlink(&self, name: &str) -> Result<bool, Error> {
        if !is_valid_link_name(name) {
            return Ok(false);
        }
        let path = self.link_path(name);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(Error::Io { path, source }),
        }
    }

    /// The link `name`, if any, without starting its runtime.
    pub fn get_link(&self, name: &str) -> Result<Option<Link>, Error> {
        if !is_valid_link_name(name) {
            return Ok(None);
        }
        let path = self.link_path(name);
        let contents = match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(Error::Io { path, source }),
        };
        let file: LinkFile =
            toml::from_str(&contents).map_err(|source| Error::Parse { path, source })?;
        Ok(Some(Link {
            name: name.to_owned(),
            dir: file.path,
        }))
    }

    /// Every link, sorted by name, without starting their runtimes.
    pub fn links(&self) -> Result<Vec<Link>, Error> {
        let links_dir = self.links_dir();
        let entries = match std::fs::read_dir(&links_dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(Error::Io {
                    path: links_dir,
                    source,
                });
            }
        };
        let mut links = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|source| Error::Io {
                path: links_dir.clone(),
                source,
            })?;
            let file_name = entry.file_name();
            let Some(name) = file_name.to_str().and_then(|n| n.strip_suffix(".toml")) else {
                continue;
            };
            if let Some(link) = self.get_link(name)? {
                links.push(link);
            }
        }
        links.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(links)
    }

    /// The linked toolchain `name`, as its runtime describes itself now. `None` if there is
    /// no such link.
    pub fn linked(&self, name: &str) -> Result<Option<Toolchain>, Error> {
        match self.get_link(name)? {
            Some(link) => describe(&link.name, &link.dir).map(Some),
            None => Ok(None),
        }
    }
}

/// Asks the runtime in `dir` to describe itself, as the toolchain linked as `name`.
fn describe(name: &str, dir: &Path) -> Result<Toolchain, Error> {
    let executable = dir.join(format!("{RUNTIME_NAME}{}", std::env::consts::EXE_SUFFIX));
    if !executable.is_file() {
        return Err(Error::Runtime {
            path: executable,
            message: "not found; build it with `cargo build -p runeengine_runtime`".into(),
        });
    }
    let output = Command::new(&executable)
        .arg(METADATA_ARG)
        .output()
        .map_err(|source| Error::Io {
            path: executable.clone(),
            source,
        })?;
    if !output.status.success() {
        return Err(Error::Runtime {
            path: executable,
            message: format!(
                "`{METADATA_ARG}` failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        });
    }
    let Ok(contents) = String::from_utf8(output.stdout) else {
        return Err(Error::Runtime {
            path: executable,
            message: format!("`{METADATA_ARG}` printed invalid UTF-8"),
        });
    };
    let mut toolchain = Toolchain::from_metadata(&contents, dir, &executable)?;
    toolchain.link = Some(name.to_owned());
    Ok(toolchain)
}
