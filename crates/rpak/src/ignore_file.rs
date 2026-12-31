//! Reading a project's assets, but for those its `.rpakignore` leaves out.

use crate::package::ASSETS_DIR;
use crate::{Error, Excluded, IGNORE_FILE_NAME};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

/// What is left out unless `.rpakignore` takes it back: files that systems and editors leave
/// behind, and hidden ones, which may hold secrets (`.env`).
const DEFAULTS: [&str; 3] = [".*", "Thumbs.db", "desktop.ini"];

/// The contents of assets, by path inside [`ASSETS_DIR`].
type Assets = BTreeMap<String, Vec<u8>>;

/// The assets of the project in `dir`, and what is left out of them.
pub(crate) fn read_assets(dir: &Path) -> Result<(Assets, Vec<Excluded>), Error> {
    let (paths, excluded) = list_assets(dir)?;
    let read = |name: String| {
        let path = dir.join(ASSETS_DIR).join(&name);
        let data = std::fs::read(&path).map_err(|e| error(&path, e))?;
        Ok((name, data))
    };
    let assets = paths.into_iter().map(read).collect::<Result<_, _>>()?;
    Ok((assets, excluded))
}

/// The paths of the assets that an rpak of the project in `dir` has, inside [`ASSETS_DIR`], and what is
/// left out of them (see [`IGNORE_FILE_NAME`]), sorted by path. The files are not read.
pub fn list_assets(dir: impl AsRef<Path>) -> Result<(BTreeSet<String>, Vec<Excluded>), Error> {
    let dir = dir.as_ref();
    let mut reader = Reader {
        rules: rules(dir)?,
        assets: BTreeSet::new(),
        excluded: Vec::new(),
    };
    let assets_dir = dir.join(ASSETS_DIR);
    if assets_dir.is_dir() {
        let excluded = reader.excludes(ASSETS_DIR, true, false);
        reader.read_dir(&assets_dir, "", excluded)?;
    }
    reader.excluded.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((reader.assets, reader.excluded))
}

fn rules(dir: &Path) -> Result<Gitignore, Error> {
    let path = dir.join(IGNORE_FILE_NAME);
    let contents = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        contents => contents.map_err(|e| error(&path, e))?,
    };
    // Patterns are matched against paths inside the project, whatever its directory.
    let mut builder = GitignoreBuilder::new("");
    for line in DEFAULTS {
        builder
            .add_line(None, line)
            .expect("the defaults are valid");
    }
    let contents = contents.trim_start_matches('\u{feff}');
    for (number, line) in (1..).zip(contents.lines()) {
        builder
            .add_line(None, line)
            .map_err(|e| Error::Ignore(format!("line {number}: {e}")))?;
    }
    builder.build().map_err(|e| Error::Ignore(e.to_string()))
}

struct Reader {
    rules: Gitignore,
    assets: BTreeSet<String>,
    excluded: Vec<Excluded>,
}

impl Reader {
    /// Whether the file or directory `path`, inside the project directory, is left out. As in Git,
    /// nothing in a directory that is can be taken back.
    fn excludes(&self, path: &str, is_dir: bool, parent: bool) -> bool {
        parent || self.rules.matched(path, is_dir).is_ignore()
    }

    /// Lists `dir`, whose files' paths start with `prefix`.
    fn read_dir(&mut self, dir: &Path, prefix: &str, excluded: bool) -> Result<(), Error> {
        for entry in std::fs::read_dir(dir).map_err(|e| error(dir, e))? {
            let path = entry.map_err(|e| error(dir, e))?.path();
            let is_dir = path.is_dir();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                return Err(error(&path, io::Error::other("the name is not UTF-8")));
            };
            let name = format!("{prefix}{name}");
            let excluded = self.excludes(&format!("{ASSETS_DIR}/{name}"), is_dir, excluded);
            if is_dir {
                self.read_dir(&path, &format!("{name}/"), excluded)?;
            } else if excluded {
                // Only told about, so a broken link is no reason to fail.
                let size = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
                let path = format!("{ASSETS_DIR}/{name}");
                self.excluded.push(Excluded { path, size });
            } else {
                self.assets.insert(name);
            }
        }
        Ok(())
    }
}

fn error(path: &Path, source: io::Error) -> Error {
    Error::Io {
        path: path.to_owned(),
        source,
    }
}
