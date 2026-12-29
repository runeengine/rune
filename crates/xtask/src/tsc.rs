//! `cargo xtask install-tsc`: the compiler of TypeScript, which the web prototype checks its types
//! with (`cargo run -p e2e -- types` in `prototypes/web`). It is a program that needs no Node.js.
//!
//! It goes in `.tools/tsc` of the clone, where `e2e` looks before `PATH`, so nothing outside the
//! clone is changed.

use crate::Result;
use flate2::read::GzDecoder;
use semver::Version;
use sha2::{Digest, Sha512};
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What is installed. To raise it, change the hashes too: the npm registry has them, in base64, as
/// `dist.integrity` of `https://registry.npmjs.org/@typescript/typescript-<package>/<version>`.
const VERSION: Version = Version::new(7, 1, 2);

/// Before it, the compiler was a script for Node.js.
const OLDEST: u64 = 7;

struct Build {
    os: &'static str,
    arch: &'static str,
    package: &'static str,
    /// Of the package, so that a replaced one is refused.
    sha512: &'static str,
}

const BUILDS: [Build; 6] = [
    Build {
        os: "windows",
        arch: "x86_64",
        package: "win32-x64",
        sha512: "48d55d19a20eab526edc3c206c5a7a6603b798b8d1d8695abfc55991355c7e5d\
                 f2ad55675395d72872c7cd236eb90ce1fde07bd80ffe7a4a9e277bebf287ef81",
    },
    Build {
        os: "windows",
        arch: "aarch64",
        package: "win32-arm64",
        sha512: "ad7d38ca087227f8fe307793678b45f94106c49779a2edef37cfcc8443f51f28\
                 86c310f1f9d8ba016bfb8df429a415b92f7d5df5e22b68882423ae120f062214",
    },
    Build {
        os: "macos",
        arch: "x86_64",
        package: "darwin-x64",
        sha512: "33a958a8ffd1464fd1eea842d7fd70e76f536bd8fec4f98f0b4ed556a25f7cf4\
                 43712795ea06a916edf3ea4a63bfca6de43dee9238e89c6ece67eea569ae00f5",
    },
    Build {
        os: "macos",
        arch: "aarch64",
        package: "darwin-arm64",
        sha512: "44e56087c76d8a9a1910f17ff624f42978e649862a12f264134959d38842397b\
                 8933b69a664fdcaa8ae48d34f14e0e5f94d3668139229c830a2eca3bc6ca9000",
    },
    Build {
        os: "linux",
        arch: "x86_64",
        package: "linux-x64",
        sha512: "2d2bff26d3793961426e9b51381525aa019a605d5fee817c8c30afad98862144\
                 0965911f09623a40f5735772ffa3c6add0f6af3d2ceb8d585f50f76926f83472",
    },
    Build {
        os: "linux",
        arch: "aarch64",
        package: "linux-arm64",
        sha512: "cead246047890b6dc37e01aa87c9aec4e2440213716d6a6c1e98f3d6249ec7bb\
                 0eee65f9b4666c2cf9881903bb22424f41834bc524115f8147a6f1f4f78b93d7",
    },
];

/// Installs the compiler for the clone at `root`, unless it has it or `PATH` has one that is new
/// enough.
pub fn install(root: &Path) -> Result<()> {
    let tools = root.join(".tools");
    let installed = tools.join("tsc");
    if version_of(program(&installed).as_os_str()) == Some(VERSION) {
        eprintln!("tsc {VERSION} is installed");
        return Ok(());
    }
    // One that is installed here is used before that of `PATH`: an old one is replaced.
    if !installed.exists()
        && let Some(version) = version_in_path()
        && version.major >= OLDEST
    {
        eprintln!("tsc {version} is in PATH");
        return Ok(());
    }
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let Some(build) = BUILDS.iter().find(|b| b.os == os && b.arch == arch) else {
        eprintln!(
            "warning: there is no tsc for {os} on {arch}: only the types of the web prototype \
             cannot be checked"
        );
        return Ok(());
    };

    fs::create_dir_all(&tools)?;
    // In the same directory, so that it can be renamed.
    let new = tools.join("tsc.new");
    remove(&new)?;
    let archive = download(build)?;
    unpack(&archive, &new)?;
    let version = version_of(program(&new).as_os_str());
    if version != Some(VERSION) {
        return Err(format!("the tsc in {} does not run", new.display()).into());
    }
    remove(&installed)?;
    fs::rename(&new, &installed)?;
    eprintln!("installed tsc {VERSION} in .tools/tsc");
    Ok(())
}

/// The compiler in the directory of its package. The types of the language and of browsers are
/// files beside it.
fn program(package: &Path) -> PathBuf {
    package
        .join("lib")
        .join(format!("tsc{}", std::env::consts::EXE_SUFFIX))
}

fn version_in_path() -> Option<Version> {
    if cfg!(windows) {
        // Installed with npm it is a script, which only the shell finds.
        version(Command::new("cmd").args(["/C", "tsc"]))
    } else {
        version_of(OsStr::new("tsc"))
    }
}

fn version_of(program: &OsStr) -> Option<Version> {
    version(&mut Command::new(program))
}

/// What `tsc --version` prints: `Version 7.1.2`. `None` if there is no such program.
fn version(command: &mut Command) -> Option<Version> {
    let output = command.arg("--version").output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    Version::parse(text.trim().strip_prefix("Version ")?).ok()
}

/// With curl, which Windows and macOS come with: an HTTP client would be built for every task.
fn download(build: &Build) -> Result<Vec<u8>> {
    let name = format!("typescript-{}", build.package);
    let url = format!("https://registry.npmjs.org/@typescript/{name}/-/{name}-{VERSION}.tgz");
    eprintln!("> curl {url}");
    let output = Command::new("curl")
        .args(["--proto", "=https", "--tlsv1.2", "-sSfL", &url])
        .output()
        .map_err(|e| format!("cannot run `curl`: {e}"))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(format!("cannot download {url}: {}", error.trim()).into());
    }
    check(&output.stdout, build.sha512).map_err(|e| format!("{url}: {e}"))?;
    Ok(output.stdout)
}

fn check(data: &[u8], expected: &str) -> Result<()> {
    let sha512: String = Sha512::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if sha512 != expected {
        return Err(format!("SHA-512 {sha512} is not the expected {expected}").into());
    }
    Ok(())
}

/// Unpacks an npm package, whose files are all in `package`, as `to`.
fn unpack(archive: &[u8], to: &Path) -> Result<()> {
    let dir = to.with_extension("unpacked");
    remove(&dir)?;
    tar::Archive::new(GzDecoder::new(archive)).unpack(&dir)?;
    fs::rename(dir.join("package"), to)?;
    remove(&dir)
}

fn remove(dir: &Path) -> Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != ErrorKind::NotFound => {
            Err(format!("cannot remove {}: {e}", dir.display()).into())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaced_packages_are_refused() {
        let sha512 = "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
                      2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f";
        check(b"abc", sha512).unwrap();
        check(b"abd", sha512).unwrap_err();
    }

    #[test]
    fn missing_programs_have_no_version() {
        assert_eq!(version_of(OsStr::new("no-such-tsc")), None);
    }
}
