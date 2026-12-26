//! The projects a front has run, remembered so that `rune toolchain gc` knows which
//! toolchains they need.
//!
//! ```toml
//! # <toolchains>/projects.toml
//! [[project]]
//! dir = "/home/me/games/hello"
//! rune = "^0.3"                   # its requirement when last run, if it had one
//! ```

use crate::store::write_atomic;
use crate::{Error, Toolchains};
use semver::VersionReq;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// File in the toolchains directory listing the projects run. Not a version, so never taken
/// for a toolchain.
pub const PROJECTS_FILE_NAME: &str = "projects.toml";

/// A project a front has run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnownProject {
    /// Its directory, absolute.
    pub dir: PathBuf,
    /// The versions it worked with when it was last run, from its `rune.toml`. `None`
    /// accepts any version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rune: Option<VersionReq>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectsFile {
    #[serde(default, rename = "project")]
    projects: Vec<KnownProject>,
}

impl Toolchains {
    fn projects_file(&self) -> PathBuf {
        self.root().join(PROJECTS_FILE_NAME)
    }

    /// The projects run so far, in the order they were first run. None if no project has
    /// been run.
    pub fn known_projects(&self) -> Result<Vec<KnownProject>, Error> {
        let path = self.projects_file();
        let contents = match std::fs::read_to_string(&path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(Error::Io { path, source }),
        };
        let file: ProjectsFile =
            toml::from_str(&contents).map_err(|source| Error::Parse { path, source })?;
        Ok(file.projects)
    }

    /// Remembers that the project in `dir` (absolute) was run, needing `rune`.
    pub fn remember_project(&self, dir: &Path, rune: Option<&VersionReq>) -> Result<(), Error> {
        let mut projects = self.known_projects()?;
        let project = KnownProject {
            dir: dir.to_owned(),
            rune: rune.cloned(),
        };
        match projects.iter_mut().find(|known| known.dir == dir) {
            Some(known) if *known == project => return Ok(()),
            Some(known) => *known = project,
            None => projects.push(project),
        }
        self.write_projects(projects)
    }

    /// Forgets the projects in `dirs`, such as ones that no longer exist.
    pub fn forget_projects(&self, dirs: &[PathBuf]) -> Result<(), Error> {
        let mut projects = self.known_projects()?;
        let count = projects.len();
        projects.retain(|known| !dirs.contains(&known.dir));
        if projects.len() == count {
            return Ok(());
        }
        self.write_projects(projects)
    }

    fn write_projects(&self, projects: Vec<KnownProject>) -> Result<(), Error> {
        let path = self.projects_file();
        let contents =
            toml::to_string(&ProjectsFile { projects }).expect("projects serialize to TOML");
        std::fs::create_dir_all(self.root())
            .and_then(|()| write_atomic(&path, contents.as_bytes()))
            .map_err(|source| Error::Io { path, source })
    }
}
