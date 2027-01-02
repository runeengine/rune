//! Which game an rpak is, and so which saves it gets (see `docs/design/web-exports.md`, "Identity").
//!
//! Where the saves are is up to the caller. It names that place after a [`GameId`], as `rune run` does
//! with the address that a browser keeps saves by.

mod files;

pub use files::{Files, Found, Saves};

use sha2::{Digest, Sha256};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Stands for one game with its saves: always the same for the same one, and never for another.
///
/// It must not change between versions of this crate, or saves are lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GameId([u8; 32]);

impl GameId {
    /// The project in the directory `path`, which has to be absolute and without links.
    pub fn of_directory(path: &Path) -> Self {
        Self::of("directory", path.as_os_str().as_encoded_bytes())
    }

    /// The files of the project `name` that have the saves with the number `saves` of that name.
    fn of_file(name: &str, saves: u32) -> Self {
        // No name has a zero byte.
        Self::of("file", format!("{name}\0{saves}").as_bytes())
    }

    /// The game called `name` among those from the same `source`.
    fn of(source: &str, name: &[u8]) -> Self {
        let hash = Sha256::new()
            .chain_update(source)
            .chain_update([0])
            .chain_update(name)
            .finalize();
        Self(hash.into())
    }

    /// The hash that it is, for names and addresses made from it.
    pub fn hash(&self) -> &[u8; 32] {
        &self.0
    }
}

/// Why the saves of a file are not known.
#[derive(Debug)]
pub enum Error {
    /// What is remembered cannot be read.
    Read { path: PathBuf, source: io::Error },
    /// What is remembered cannot be understood. It is not taken for nothing, which would give any file
    /// the first saves of its name.
    Invalid {
        path: PathBuf,
        source: toml::de::Error,
    },
    /// Nothing can be remembered in the directory.
    Write { dir: PathBuf, source: io::Error },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "cannot read {}: {source}", path.display()),
            Self::Invalid { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Write { dir, source } => write!(f, "cannot write in {}: {source}", dir.display()),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } | Self::Write { source, .. } => Some(source),
            Self::Invalid { source, .. } => Some(source),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(game: GameId) -> String {
        game.hash().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Others would lose the saves that players have.
    #[test]
    fn games_keep_their_ids() {
        assert_eq!(
            hex(GameId::of_directory(Path::new("/games/a"))),
            "1798222b2db784cfae4c8315bd35f37fe27f8d87082f3b3c4b00727116f85a9f"
        );
        assert_eq!(
            hex(GameId::of_file("game", 1)),
            "80f87d7830bcf5d9e6ed083891755b5b8d0230dee2c842475ec8d97d1447f345"
        );
    }

    #[test]
    fn other_games_have_other_ids() {
        let ids = [
            GameId::of_directory(Path::new("a")),
            GameId::of_directory(Path::new("b")),
            GameId::of_file("a", 1),
            GameId::of_file("a", 2),
            GameId::of_file("b", 1),
        ];
        let distinct: std::collections::HashSet<_> = ids.iter().collect();
        assert_eq!(distinct.len(), ids.len());
    }
}
