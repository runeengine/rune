//! `rune-web-server export`: writes the page to a directory, for a site to serve.

use crate::{RPAK, files};
use clap::{Parser, Subcommand};
use rpak::{Limits, Package};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "rune-web-server",
    about = "Serves a Rune project to a browser: `rune run --web` starts it"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Write the page that runs rpaks to a directory, for a site to serve
    Export {
        /// Created if missing. An earlier export there is updated; its old builds are kept, since
        /// pages that are open still ask for them
        dir: PathBuf,
        /// The rpak the page runs. Without it, the page asks for one
        #[arg(long)]
        rpak: Option<PathBuf>,
    },
}

/// What `index.html` has for an rpak to run, and says which with.
const NO_RPAK: &str = r#"<meta name="rune-rpak" content="" />"#;

/// Whether these arguments are for [`run`], rather than those `rune` starts a project with.
pub fn is_asked_for(args: &[std::ffi::OsString]) -> bool {
    args.first()
        .is_some_and(|arg| arg == "export" || arg == "help" || arg == "--help" || arg == "-h")
}

/// Does what the arguments of the process say, or exits if they are wrong.
pub fn run(www: &Path) -> Result<(), Box<dyn Error>> {
    let Command::Export { dir, rpak } = Cli::parse().command;
    export(www, &dir, rpak.as_deref())?;
    println!("exported to {}", dir.display());
    Ok(())
}

fn export(www: &Path, dir: &Path, rpak: Option<&Path>) -> Result<(), Box<dyn Error>> {
    // All that can be wrong with what was given first, so that nothing is left half written.
    let rpak = rpak
        .map(|path| read_rpak(path).map_err(|e| format!("{}: {e}", path.display())))
        .transpose()?;
    let used = dir.is_dir() && fs::read_dir(dir)?.next().is_some();
    if used && !dir.join("pkg/build.js").is_file() {
        return Err(format!(
            "{} has other files in it: name a new directory, or one of an earlier export",
            dir.display()
        )
        .into());
    }
    let mut page = fs::read_to_string(www.join("index.html"))?;
    if rpak.is_some() {
        if !page.contains(NO_RPAK) {
            return Err("the page has no place for the rpak".into());
        }
        page = page.replace(NO_RPAK, &NO_RPAK.replace("\"\"", &format!("\"{RPAK}\"")));
    }

    let files = files(www)?;
    for (path, file) in &files {
        let to = dir.join(path.trim_start_matches('/'));
        fs::create_dir_all(to.parent().unwrap_or(dir))?;
        fs::copy(file, &to)?;
        if !files.contains_key(&format!("{path}.br")) {
            remove_compressed(&to)?;
        }
    }
    fs::write(dir.join("index.html"), page)?;
    if let Some(rpak) = rpak {
        fs::write(dir.join(RPAK), rpak)?;
        remove_compressed(&dir.join(RPAK))?;
    }
    Ok(())
}

/// Removes what an earlier export, or the site, compressed of the file at `path`: servers would send
/// that in place of what is there now.
fn remove_compressed(path: &Path) -> std::io::Result<()> {
    let mut compressed = path.as_os_str().to_owned();
    compressed.push(".br");
    match fs::remove_file(compressed) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The rpak at `path`, if it is one.
fn read_rpak(path: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    let archive = fs::read(path)?;
    Package::from_archive(&archive, Limits::default())?;
    Ok(archive)
}
