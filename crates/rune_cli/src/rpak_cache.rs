//! The rpaks `rune run` unpacked, in `~/.rune/cache/rpaks/<hash of the archive>/`: listing and
//! removing them. The directories are all there is, without an index. Any can be removed when it
//! is not running, since the rpak it came from can be unpacked again.

use crate::cli::RpakCommand;
use crate::rpak::{inspect, printable};
use crate::size;
use rune_manifest::MANIFEST_FILE_NAME;
use scribe::output::Failure;
use serde::Serialize;
use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

/// How much of a hash is shown.
const SHORT_HASH: usize = 12;

/// Older directories under a temporary name are what a `rune` that was stopped left behind.
const TEMPORARY_FOR: Duration = Duration::from_secs(60 * 60);

pub fn command(command: &RpakCommand) -> ExitCode {
    let root = || {
        scribe::RuneHome::from_env()
            .map(|home| home.rpaks_dir())
            .map_err(|e| e.to_string())
    };
    let done = match command {
        RpakCommand::Inspect {
            file,
            files,
            output,
        } => {
            return output.print(inspect(file, *files), |rpak| println!("{rpak}"));
        }
        RpakCommand::List { output } => return output.print(list(), print_list),
        RpakCommand::Remove { rpaks } => root().and_then(|root| remove(&root, rpaks)),
        RpakCommand::Clean { dry_run } => root().and_then(|root| clean(&root, *dry_run)),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// An unpacked rpak.
#[derive(Debug, Clone)]
struct Unpacked {
    hash: String,
    dir: PathBuf,
    /// Name and version of the project; `None` when its `rune.toml` cannot be read.
    project: Option<(String, String)>,
    size: u64,
}

impl Unpacked {
    fn describe(&self) -> String {
        let hash = self.hash.get(..SHORT_HASH).unwrap_or(&self.hash);
        match &self.project {
            Some((name, version)) => {
                format!("{} {version} ({hash})", printable(name))
            }
            None => format!("unreadable rpak ({hash})"),
        }
    }

    /// Whether `wanted` names it, as `NAME` or `NAME@VERSION`.
    fn is_named(&self, wanted: &str) -> bool {
        self.project.as_ref().is_some_and(|(name, version)| {
            name == wanted
                || wanted
                    .strip_prefix(name.as_str())
                    .and_then(|rest| rest.strip_prefix('@'))
                    == Some(version)
        })
    }
}

/// Says that the rpak unpacked in `dir` is running for as long as what it returns is kept.
pub fn in_use(dir: &Path) -> Result<File, String> {
    let path = dir.join(MANIFEST_FILE_NAME);
    let open = || {
        let file = File::open(&path)?;
        match file.lock_shared() {
            // Some file systems have no locks: it runs all the same.
            Err(e) if e.kind() != io::ErrorKind::Unsupported => Err(e),
            _ => Ok(file),
        }
    };
    open().map_err(|e| format!("{}: {e}", path.display()))
}

/// The unpacked rpaks in `root`, by name, version and hash.
fn unpacked(root: &Path) -> Result<Vec<Unpacked>, String> {
    let mut rpaks = Vec::new();
    for dir in dirs(root)? {
        let Some(hash) = hash(&dir) else { continue };
        let project = rune_manifest::read_manifest(&dir)
            .ok()
            .map(|manifest| manifest.project);
        rpaks.push((
            project
                .as_ref()
                .map(|p| (p.name.clone(), p.version.clone())),
            Unpacked {
                hash,
                size: dir_size(&dir).map_err(|e| format!("{}: {e}", dir.display()))?,
                dir,
                project: project.map(|p| (p.name, p.version.to_string())),
            },
        ));
    }
    rpaks.sort_by(|(a, rpak_a), (b, rpak_b)| a.cmp(b).then_with(|| rpak_a.hash.cmp(&rpak_b.hash)));
    Ok(rpaks.into_iter().map(|(_, rpak)| rpak).collect())
}

/// The hash `dir` is named after; `None` for a temporary name.
pub fn hash(dir: &Path) -> Option<String> {
    let name = dir.file_name()?.to_str()?;
    (!name.starts_with('.')).then(|| name.to_owned())
}

fn dirs(root: &Path) -> Result<Vec<PathBuf>, String> {
    let error = |e: io::Error| format!("{}: {e}", root.display());
    let entries = match std::fs::read_dir(root) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(error)?,
    };
    let mut dirs = Vec::new();
    for entry in entries {
        let entry = entry.map_err(error)?;
        if entry.file_type().map_err(error)?.is_dir() {
            dirs.push(entry.path());
        }
    }
    Ok(dirs)
}

fn dir_size(dir: &Path) -> io::Result<u64> {
    let mut size = 0;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        size += if entry.file_type()?.is_dir() {
            dir_size(&entry.path())?
        } else {
            entry.metadata()?.len()
        };
    }
    Ok(size)
}

/// The unpacked rpaks, as they are shown.
#[derive(Serialize)]
struct List {
    dir: PathBuf,
    /// Of all.
    size: u64,
    rpaks: Vec<Listed>,
}

#[derive(Serialize)]
struct Listed {
    /// Name and version of the project; `None` when its `rune.toml` cannot be read.
    name: Option<String>,
    version: Option<String>,
    hash: String,
    size: u64,
    #[serde(skip)]
    description: String,
}

fn list() -> Result<List, Failure> {
    let dir = scribe::RuneHome::from_env()?.rpaks_dir();
    let rpaks = unpacked(&dir).map_err(|e| Failure::new("io", e))?;
    Ok(List {
        dir,
        size: rpaks.iter().map(|rpak| rpak.size).sum(),
        rpaks: rpaks
            .into_iter()
            .map(|rpak| {
                let description = rpak.describe();
                let (name, version) = rpak.project.unzip();
                Listed {
                    name: name.as_deref().map(printable),
                    version,
                    hash: rpak.hash,
                    size: rpak.size,
                    description,
                }
            })
            .collect(),
    })
}

fn print_list(list: &List) {
    if list.rpaks.is_empty() {
        println!("no rpaks unpacked");
        return;
    }
    for rpak in &list.rpaks {
        println!("{}  {}", rpak.description, size(rpak.size));
    }
    println!("total: {} in {}", size(list.size), list.dir.display());
}

fn remove(root: &Path, wanted: &[String]) -> Result<(), String> {
    let rpaks = unpacked(root)?;
    // All are looked up first, so that a mistyped one removes nothing.
    let mut chosen: Vec<&Unpacked> = Vec::new();
    for wanted in wanted {
        for rpak in find(&rpaks, wanted)? {
            if !chosen.iter().any(|other| other.hash == rpak.hash) {
                chosen.push(rpak);
            }
        }
    }
    match remove_all(root, &chosen, false)? {
        0 => Ok(()),
        kept => Err(format!("{kept} not removed: stop what is running first")),
    }
}

/// The rpaks `wanted` names: every one of that name (and version), or else the one whose hash
/// starts so.
fn find<'a>(rpaks: &'a [Unpacked], wanted: &str) -> Result<Vec<&'a Unpacked>, String> {
    let named: Vec<_> = rpaks.iter().filter(|rpak| rpak.is_named(wanted)).collect();
    if !named.is_empty() {
        return Ok(named);
    }
    let by_hash: Vec<_> = rpaks
        .iter()
        .filter(|rpak| !wanted.is_empty() && rpak.hash.starts_with(wanted))
        .collect();
    match by_hash.len() {
        0 => Err(format!(
            "no unpacked rpak is `{wanted}`: see `rune rpak list`"
        )),
        1 => Ok(by_hash),
        _ => Err(format!("the hashes of several rpaks start with `{wanted}`")),
    }
}

fn clean(root: &Path, dry_run: bool) -> Result<(), String> {
    if !dry_run {
        for dir in dirs(root)? {
            let age = std::fs::metadata(&dir)
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok());
            if hash(&dir).is_none() && age.is_some_and(|age| age > TEMPORARY_FOR) {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    }
    let rpaks = unpacked(root)?;
    if rpaks.is_empty() {
        println!("no rpaks to remove");
        return Ok(());
    }
    remove_all(root, &rpaks.iter().collect::<Vec<_>>(), dry_run)?;
    Ok(())
}

/// Removes `rpaks`, but for those running, and returns how many those are.
fn remove_all(root: &Path, rpaks: &[&Unpacked], dry_run: bool) -> Result<usize, String> {
    let mut freed = 0;
    let mut kept = 0;
    for rpak in rpaks {
        if is_running(&rpak.dir) {
            eprintln!("warning: {} is running: not removed", rpak.describe());
            kept += 1;
            continue;
        }
        if dry_run {
            println!("would remove {}", rpak.describe());
        } else {
            remove_dir(root, rpak)?;
            println!("removed {}", rpak.describe());
        }
        freed += rpak.size;
    }
    let verb = if dry_run { "would free" } else { "freed" };
    println!("{verb} {}", size(freed));
    Ok(kept)
}

/// Whether a `rune run` says so (see [`in_use`]).
fn is_running(dir: &Path) -> bool {
    File::open(dir.join(MANIFEST_FILE_NAME))
        .is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Under another name first: a directory by its hash always has everything.
fn remove_dir(root: &Path, rpak: &Unpacked) -> Result<(), String> {
    let error = |e| format!("could not remove {}: {e}", rpak.dir.display());
    let temporary = root.join(format!(".{}-{}", rpak.hash, std::process::id()));
    std::fs::rename(&rpak.dir, &temporary).map_err(error)?;
    std::fs::remove_dir_all(&temporary).map_err(error)
}
