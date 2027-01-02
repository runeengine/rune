//! Which saves a game from a file gets.
//!
//! Any file can have the name of any game, so the name alone is not enough to give a file the saves of
//! another. The files that were run are remembered by their hashes, in `saves.toml`.

use crate::{Error, GameId};
use rune_toolchain::write_atomic;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// The files that were run, by the names of their projects. Those run last are at the end.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Known {
    #[serde(default)]
    games: BTreeMap<String, Vec<Ran>>,
}

/// A file that was run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Ran {
    /// The SHA-256 of the archive.
    sha256: String,
    /// Which of the saves of its name it has, counted from 1.
    saves: u32,
}

/// Which saves a file is run with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saves {
    /// Those of this number among the saves of its name, counted from 1.
    These(u32),
    /// Saves of its own, which are empty.
    New,
}

/// What is known about the saves of a file, before it is run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    /// It gets these, without a question.
    Saves(Saves),
    /// Another file of the same name was run before, and only the user knows whether this is an update of
    /// that game. If so it gets `last`, the saves of the file that was run last, and [`Saves::New`] if not.
    /// There should be no default: a wrong yes gives the saves away, and a wrong no makes them seem lost.
    Ask { last: Saves },
}

/// The files that were run, remembered in a directory.
#[derive(Debug, Clone)]
pub struct Files {
    dir: PathBuf,
}

impl Files {
    /// Those remembered in `dir`, which is made once there is something to remember.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// Which saves the file gets whose archive has the hash `sha256`, of the project `name`.
    pub fn find(&self, name: &str, sha256: &str) -> Result<Found, Error> {
        let known = Known::read(&self.dir)?;
        let ran = known.ran(name);
        let same = ran.iter().find(|file| file.sha256 == sha256);
        Ok(match (same, ran.last()) {
            (Some(same), _) => Found::Saves(Saves::These(same.saves)),
            (None, Some(last)) => Found::Ask {
                last: Saves::These(last.saves),
            },
            (None, None) => Found::Saves(Saves::New),
        })
    }

    /// Writes down that the file is run now, with `saves`, and returns the game it is with these.
    pub fn remember(&self, name: &str, sha256: &str, saves: Saves) -> Result<GameId, Error> {
        let number = remember(&self.dir, name, sha256, saves)?;
        Ok(GameId::of_file(name, number))
    }
}

/// Writes down that the file is run now, with `saves`, and returns which those are.
fn remember(dir: &Path, name: &str, sha256: &str, saves: Saves) -> Result<u32, Error> {
    let error = |source| Error::Write {
        dir: dir.to_owned(),
        source,
    };
    std::fs::create_dir_all(dir).map_err(error)?;
    // Read again under a lock: two that are started at once must not both get the same new saves.
    let lock = File::create(dir.join("lock")).map_err(error)?;
    match lock.lock() {
        // Some file systems have no locks.
        Err(e) if e.kind() != io::ErrorKind::Unsupported => return Err(error(e)),
        _ => {}
    }
    let mut known = Known::read(dir)?;
    let ran = known.games.entry(name.to_owned()).or_default();
    let saves = match saves {
        Saves::These(saves) => saves,
        Saves::New => ran.iter().map(|file| file.saves).max().unwrap_or(0) + 1,
    };
    ran.retain(|file| file.sha256 != sha256);
    ran.push(Ran {
        sha256: sha256.to_owned(),
        saves,
    });
    let toml = toml::to_string(&known).expect("names and hashes serialize to TOML");
    write_atomic(&path(dir), toml.as_bytes()).map_err(error)?;
    Ok(saves)
}

fn path(dir: &Path) -> PathBuf {
    dir.join("saves.toml")
}

impl Known {
    /// One that cannot be read is an error: starting anew would give any file the first saves.
    fn read(dir: &Path) -> Result<Self, Error> {
        let path = path(dir);
        match std::fs::read_to_string(&path) {
            Ok(toml) => toml::from_str(&toml).map_err(|source| Error::Invalid { path, source }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(Error::Read { path, source }),
        }
    }

    fn ran(&self, name: &str) -> &[Ran] {
        self.games.get(name).map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_another_file_is_asked_about() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(dir.path().join("html"));
        let find = |name, sha256| files.find(name, sha256).unwrap();
        let run = |name, sha256, saves| files.remember(name, sha256, saves).unwrap();
        let these = |saves| Found::Saves(Saves::These(saves));
        let ask = |last| Found::Ask {
            last: Saves::These(last),
        };
        let game = |saves| GameId::of_file("game", saves);

        assert_eq!(find("game", "a"), Found::Saves(Saves::New));
        assert_eq!(run("game", "a", Saves::New), game(1));
        assert_eq!(find("game", "a"), these(1));
        assert_eq!(find("@alice/game", "a"), Found::Saves(Saves::New));

        // An update.
        assert_eq!(find("game", "b"), ask(1));
        assert_eq!(run("game", "b", Saves::These(1)), game(1));
        // Another game.
        assert_eq!(find("game", "c"), ask(1));
        assert_eq!(run("game", "c", Saves::New), game(2));
        // None of them is asked about again.
        for (sha256, expected) in [("a", 1), ("b", 1), ("c", 2)] {
            assert_eq!(find("game", sha256), these(expected));
        }

        // The saves offered are those of the file that was run last.
        assert_eq!(find("game", "d"), ask(2));
        run("game", "a", Saves::These(1));
        assert_eq!(find("game", "d"), ask(1));
        assert_eq!(run("game", "d", Saves::New), game(3));
    }

    #[test]
    fn what_cannot_be_read_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(dir.path());
        std::fs::write(path(dir.path()), "games = 1").unwrap();
        files.find("game", "a").unwrap_err();
        files.remember("game", "a", Saves::New).unwrap_err();
        assert_eq!(
            std::fs::read_to_string(path(dir.path())).unwrap(),
            "games = 1"
        );
    }
}
