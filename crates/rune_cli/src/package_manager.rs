//! Guessing which package manager installed an executable from where it is. Only good for
//! telling people what to run: nothing is removed because of a guess.

use std::path::Path;

/// This package on crates.io.
const CRATE_NAME: &str = env!("CARGO_PKG_NAME");

/// A package manager, and the commands that uninstall the executable with it.
#[derive(Debug, PartialEq, Eq)]
pub struct Guess {
    pub manager: &'static str,
    pub steps: Vec<String>,
}

impl Guess {
    fn new<const N: usize>(manager: &'static str, steps: [String; N]) -> Option<Self> {
        Some(Self {
            manager,
            steps: steps.into(),
        })
    }
}

/// What seems to have installed `exe`; `None` when its path says nothing.
pub fn guess(exe: &Path) -> Option<Guess> {
    // Package managers often link to the executable from a directory in `PATH`: where it really
    // is says more, then where it was started from.
    let real = exe.canonicalize().ok();
    let paths = real.as_deref().into_iter().chain([exe]);
    paths
        .filter_map(Path::to_str)
        .find_map(|path| {
            // `canonicalize` writes Windows paths this way.
            let path = path.strip_prefix(r"\\?\").unwrap_or(path);
            from_directories(path).or_else(|| from_system(path, |path| Path::new(path).exists()))
        })
        .or_else(|| from_cargo(exe))
}

/// Package managers that keep each package in a directory of its own, named after it.
fn from_directories(path: &str) -> Option<Guess> {
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    // What follows the directories `names`, in any case: Windows and macOS ignore it.
    let after = |names: &[&str]| {
        let start = parts.windows(names.len()).position(|window| {
            window
                .iter()
                .zip(names)
                .all(|(part, name)| part.eq_ignore_ascii_case(name))
        })?;
        // The last part is the executable, not a package.
        parts[..parts.len() - 1]
            .get(start + names.len())
            .filter(|package| !package.is_empty())
            .copied()
    };

    if let Some(formula) = after(&["Cellar"]) {
        return Guess::new("Homebrew", [format!("brew uninstall {formula}")]);
    }
    if let Some(cask) = after(&["Caskroom"]) {
        return Guess::new("Homebrew", [format!("brew uninstall --cask {cask}")]);
    }
    if let Some(package) = after(&["WinGet", "Packages"]) {
        // `<id>_<source>`, such as `Some.Tool_Microsoft.Winget.Source_8wekyb3d8bbwe`.
        let id = package.split_once("_Microsoft.").map_or(package, |p| p.0);
        return Guess::new("winget", [format!("winget uninstall --id {id}")]);
    }
    if let Some(app) = after(&["scoop", "apps"]) {
        return Guess::new("Scoop", [format!("scoop uninstall {app}")]);
    }
    if let Some(package) = after(&["chocolatey", "lib"]) {
        return Guess::new("Chocolatey", [format!("choco uninstall {package}")]);
    }
    if let Some(tool) = after(&["mise", "installs"]) {
        return Guess::new(
            "mise",
            [
                format!("mise ls    # names the tool, {tool} here"),
                "mise uninstall --all <TOOL>".into(),
            ],
        );
    }
    if let Some(plugin) = after(&[".asdf", "installs"]) {
        let version = after(&[".asdf", "installs", plugin]).unwrap_or("<VERSION>");
        return Guess::new("asdf", [format!("asdf uninstall {plugin} {version}")]);
    }
    if path.starts_with("/nix/store/") {
        return Guess::new(
            "Nix",
            [
                "nix profile list    # names the package, unless your configuration has it".into(),
                "nix profile remove <PACKAGE>".into(),
            ],
        );
    }
    if path.starts_with("/snap/")
        && let Some(snap) = after(&["snap"])
    {
        return Guess::new("Snap", [format!("sudo snap remove {snap}")]);
    }
    None
}

/// Package managers of the system, which put every executable in the same directory: known by
/// what `exists` on this system. `/usr/local` is not theirs.
fn from_system(path: &str, exists: impl Fn(&str) -> bool) -> Option<Guess> {
    let quoted = quote(path);
    // Asks which package has the file, then removes that one.
    let ask = |manager, query: &str, remove: &str| {
        Guess::new(
            manager,
            [
                format!("{query} {quoted}    # names the package"),
                format!("sudo {remove} <PACKAGE>"),
            ],
        )
    };
    if path.starts_with("/opt/local/") {
        return ask("MacPorts", "port provides", "port uninstall");
    }
    if !path.starts_with("/usr/bin/") && !path.starts_with("/bin/") {
        return None;
    }
    if exists("/var/lib/pacman/local") {
        ask("pacman", "pacman -Qo", "pacman -R")
    } else if exists("/var/lib/dpkg/status") {
        ask("APT", "dpkg -S", "apt remove")
    } else if exists("/sbin/apk") {
        ask("apk", "apk info --who-owns", "apk del")
    } else if exists("/usr/bin/zypper") {
        ask("Zypper", "rpm -qf", "zypper remove")
    } else if exists("/usr/bin/dnf") {
        ask("DNF", "rpm -qf", "dnf remove")
    } else {
        None
    }
}

/// `cargo install`, which records what it installed beside `bin`, also with `--root`.
fn from_cargo(exe: &Path) -> Option<Guess> {
    let root = exe.parent()?.parent()?;
    let cargo_home = std::env::var_os("CARGO_HOME")
        .filter(|home| !home.is_empty())
        .map(Into::into)
        .or_else(|| Some(std::env::home_dir()?.join(".cargo")));
    let in_cargo_home = cargo_home.is_some_and(|home| home == root);
    let recorded = std::fs::read_to_string(root.join(".crates.toml"))
        .is_ok_and(|crates| crates.contains(&format!("\"{CRATE_NAME} ")));
    if in_cargo_home && exe.parent()?.ends_with("bin") {
        Guess::new("Cargo", [format!("cargo uninstall {CRATE_NAME}")])
    } else if recorded {
        let root = quote(&root.display().to_string());
        Guess::new(
            "Cargo",
            [format!("cargo uninstall --root {root} {CRATE_NAME}")],
        )
    } else {
        None
    }
}

/// `path` as an argument in a shell.
fn quote(path: &str) -> String {
    if path.contains(char::is_whitespace) {
        format!("\"{path}\"")
    } else {
        path.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_directory_per_package_names_it() {
        for (path, manager, step) in [
            (
                "/opt/homebrew/Cellar/rune/0.1.2/bin/rune",
                "Homebrew",
                "brew uninstall rune",
            ),
            (
                "/opt/homebrew/Caskroom/rune/0.1.2/rune",
                "Homebrew",
                "brew uninstall --cask rune",
            ),
            (
                r"C:\Users\me\AppData\Local\Microsoft\WinGet\Packages\Rune.Rune_Microsoft.Winget.Source_8wekyb3d8bbwe\rune.exe",
                "winget",
                "winget uninstall --id Rune.Rune",
            ),
            (
                r"C:\Users\me\scoop\apps\rune\current\rune.exe",
                "Scoop",
                "scoop uninstall rune",
            ),
            (
                r"C:\ProgramData\chocolatey\lib\rune\tools\rune.exe",
                "Chocolatey",
                "choco uninstall rune",
            ),
            (
                "/home/me/.asdf/installs/rune/0.1.2/bin/rune",
                "asdf",
                "asdf uninstall rune 0.1.2",
            ),
            ("/snap/rune/12/bin/rune", "Snap", "sudo snap remove rune"),
        ] {
            let guess = from_directories(path).unwrap_or_else(|| panic!("no guess for {path}"));
            assert_eq!((guess.manager, guess.steps[0].as_str()), (manager, step));
        }
        let manager = |path| from_directories(path).map(|guess| guess.manager);
        assert_eq!(manager("/nix/store/abc-rune-0.1.2/bin/rune"), Some("Nix"));
        assert_eq!(
            manager("/home/me/.local/share/mise/installs/cargo-rune/0.1.2/bin/rune"),
            Some("mise")
        );
        assert_eq!(manager("/home/me/rune/target/debug/rune"), None);
        // The executable itself is not a package.
        assert_eq!(manager("/home/me/Cellar/rune"), None);
    }

    #[test]
    fn a_system_directory_belongs_to_the_systems_package_manager() {
        let on = |path, marker: &str| {
            from_system(path, |path| path == marker).map(|guess| guess.manager)
        };
        assert_eq!(on("/usr/bin/rune", "/var/lib/dpkg/status"), Some("APT"));
        assert_eq!(on("/usr/bin/rune", "/var/lib/pacman/local"), Some("pacman"));
        assert_eq!(on("/usr/bin/rune", "/usr/bin/dnf"), Some("DNF"));
        assert_eq!(on("/usr/bin/rune", ""), None);
        assert_eq!(on("/usr/local/bin/rune", "/var/lib/dpkg/status"), None);
    }
}
