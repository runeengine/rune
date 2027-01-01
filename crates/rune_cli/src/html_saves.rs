//! Which saves a game from an rpak file gets (see `docs/design/web-exports.md`, "Saves of files").
//!
//! Any file can have the name of any game, so the name alone is not enough to give a file the saves of
//! another. The files that were run are remembered by their hashes, in `~/.rune/html/saves.toml`, and
//! the user is asked about others.

use rune_toolchain::write_atomic;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, IsTerminal, Write};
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

/// What a file gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Saves {
    These(u32),
    New,
    /// What the user says: these, of the file that was run last, or new ones.
    Ask(u32),
}

/// Which saves the file whose archive has the hash `sha256`, of the project `name`, gets. `dir` is where
/// that is remembered. Asks the user, if it has to.
pub fn choose(dir: &Path, name: &str, sha256: &str) -> Result<u32, String> {
    let saves = match saves_of(Known::read(dir)?.ran(name), sha256) {
        Saves::Ask(last) => {
            if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
                return Err(format!(
                    "this is not the file of {name} that was run before, and there is no terminal \
                     to ask in whether it may have the saves of that one: run it in a terminal once"
                ));
            }
            if ask(name, &mut io::stdin().lock(), &mut io::stderr())? {
                Saves::These(last)
            } else {
                Saves::New
            }
        }
        known => known,
    };
    remember(dir, name, sha256, saves)
}

fn saves_of(ran: &[Ran], sha256: &str) -> Saves {
    match (ran.iter().find(|file| file.sha256 == sha256), ran.last()) {
        (Some(same), _) => Saves::These(same.saves),
        (None, Some(last)) => Saves::Ask(last.saves),
        (None, None) => Saves::New,
    }
}

/// Asks whether another file is an update of the game called `name`. There is no default: a wrong yes
/// gives the saves away, and a wrong no makes them seem lost.
fn ask(name: &str, input: &mut dyn BufRead, output: &mut dyn Write) -> Result<bool, String> {
    let error = |e: io::Error| format!("cannot ask about the saves: {e}");
    writeln!(
        output,
        "This is not the file of {name} that was run before. If it is an update of the same game,\n\
         continue with its saves. Otherwise it starts with saves of its own."
    )
    .map_err(error)?;
    loop {
        write!(output, "Continue with the saves? [y/n] ").map_err(error)?;
        output.flush().map_err(error)?;
        let mut answer = String::new();
        if input.read_line(&mut answer).map_err(error)? == 0 {
            return Err("not run: it was not said whether to continue with the saves".to_owned());
        }
        match answer.trim().to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "n" | "no" => return Ok(false),
            _ => {}
        }
    }
}

/// Writes down that the file is run now, with `saves`, and returns which those are.
fn remember(dir: &Path, name: &str, sha256: &str, saves: Saves) -> Result<u32, String> {
    let error = |e: io::Error| format!("cannot write in {}: {e}", dir.display());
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
        Saves::These(saves) | Saves::Ask(saves) => saves,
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
    fn read(dir: &Path) -> Result<Self, String> {
        let path = path(dir);
        match std::fs::read_to_string(&path) {
            Ok(toml) => toml::from_str(&toml).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("cannot read {}: {e}", path.display())),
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
        let dir = &dir.path().join("html");
        let saves = |name, sha256| saves_of(Known::read(dir).unwrap().ran(name), sha256);
        let run = |name, sha256, saves| remember(dir, name, sha256, saves).unwrap();

        assert_eq!(saves("game", "a"), Saves::New);
        assert_eq!(run("game", "a", Saves::New), 1);
        assert_eq!(saves("game", "a"), Saves::These(1));
        assert_eq!(saves("@alice/game", "a"), Saves::New);

        // An update.
        assert_eq!(saves("game", "b"), Saves::Ask(1));
        assert_eq!(run("game", "b", Saves::These(1)), 1);
        // Another game.
        assert_eq!(saves("game", "c"), Saves::Ask(1));
        assert_eq!(run("game", "c", Saves::New), 2);
        // None of them is asked about again.
        for (sha256, expected) in [("a", 1), ("b", 1), ("c", 2)] {
            assert_eq!(saves("game", sha256), Saves::These(expected));
        }

        // The saves offered are those of the file that was run last.
        assert_eq!(saves("game", "d"), Saves::Ask(2));
        run("game", "a", Saves::These(1));
        assert_eq!(saves("game", "d"), Saves::Ask(1));
        assert_eq!(run("game", "d", Saves::New), 3);
    }

    #[test]
    fn the_answer_has_no_default() {
        let ask = |answers: &str| ask("game", &mut answers.as_bytes(), &mut Vec::new());
        assert_eq!(ask("y\n"), Ok(true));
        assert_eq!(ask(" No \n"), Ok(false));
        assert_eq!(ask("\nwhat\nyes\n"), Ok(true));
        ask("").unwrap_err();
        ask("\n").unwrap_err();
    }

    #[test]
    fn what_cannot_be_read_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(path(dir.path()), "games = 1").unwrap();
        choose(dir.path(), "game", "a").unwrap_err();
        remember(dir.path(), "game", "a", Saves::New).unwrap_err();
        assert_eq!(
            std::fs::read_to_string(path(dir.path())).unwrap(),
            "games = 1"
        );
    }
}
