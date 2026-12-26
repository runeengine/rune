//! `cargo xtask package-runtime`: a built runtime into a toolchain archive.

use crate::Result;
use flate2::{Compression, GzBuilder};
use rune_toolchain::{Archive, METADATA_ARG, runtime_metadata};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What packaging one target records for the index, written next to its archive as
/// `<archive>.json` and gathered by `publish-index`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fragment {
    pub version: Version,
    pub target: String,
    /// Contract versions the runtime speaks, as in its `toolchain.toml`.
    pub contracts: Vec<u32>,
    pub archive: Archive,
}

/// The result of [`package_runtime`].
#[derive(Debug, Clone)]
pub struct Packaged {
    pub archive_path: PathBuf,
    pub fragment_path: PathBuf,
    pub fragment: Fragment,
}

/// File name of the runtime executable on `target`.
pub fn executable_name(target: &str) -> String {
    if target.contains("-windows") {
        "rune-rt.exe".to_owned()
    } else {
        "rune-rt".to_owned()
    }
}

/// File name of the archive of `version` for `target`.
pub fn archive_file_name(version: &Version, target: &str) -> String {
    format!("rune-runtime-{version}-{target}.tar.gz")
}

/// Packs the runtime executable `exe`, built for `target`, as `version` into
/// `<out>/<archive>` and records it in `<out>/<archive>.json`.
///
/// `toolchain.toml` is written with [`runtime_metadata`], the function the runtime prints
/// it with, so the runtime is not run: it may be built for another target.
pub fn package_runtime(
    version: &Version,
    target: &str,
    exe: &Path,
    out: &Path,
) -> Result<Packaged> {
    if target.is_empty()
        || !target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(format!("invalid target `{target}`").into());
    }
    let executable =
        std::fs::read(exe).map_err(|e| format!("cannot read {}: {e}", exe.display()))?;
    let name = executable_name(target);
    let metadata = runtime_metadata(version, &name);
    // The index lists the contracts the packaged toolchain.toml does.
    #[derive(Deserialize)]
    struct Contracts {
        contracts: Vec<u32>,
    }
    let Contracts { contracts } = toml::from_str(&metadata)?;
    let archive = tar_gz(&[
        ("toolchain.toml", metadata.as_bytes(), 0o644),
        (&name, &executable, 0o755),
    ]);

    std::fs::create_dir_all(out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
    let file = archive_file_name(version, target);
    let archive_path = out.join(&file);
    std::fs::write(&archive_path, &archive)
        .map_err(|e| format!("cannot write {}: {e}", archive_path.display()))?;

    let fragment = Fragment {
        version: version.clone(),
        target: target.to_owned(),
        contracts,
        archive: Archive::of(file.clone(), &archive),
    };
    let fragment_path = out.join(format!("{file}.json"));
    let mut json = serde_json::to_vec_pretty(&fragment)?;
    json.push(b'\n');
    std::fs::write(&fragment_path, json)
        .map_err(|e| format!("cannot write {}: {e}", fragment_path.display()))?;
    Ok(Packaged {
        archive_path,
        fragment_path,
        fragment,
    })
}

/// Runs `exe` with `--toolchain-metadata` and checks that it describes itself as the
/// `toolchain.toml` packaged for it does: that the archive holds the runtime it should. Only
/// possible where `exe` can run.
pub fn check_runtime(exe: &Path, version: &Version, target: &str) -> Result<()> {
    let output = std::process::Command::new(exe)
        .arg(METADATA_ARG)
        .output()
        .map_err(|e| format!("cannot run {}: {e}", exe.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} {METADATA_ARG} failed ({}): {}",
            exe.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    let printed = String::from_utf8_lossy(&output.stdout);
    let packaged = runtime_metadata(version, executable_name(target));
    // The runtime names its own file, which may have been built under another name.
    let normalize = |text: &str| -> Result<toml::Table> {
        let mut table: toml::Table = text.parse()?;
        table.remove("executable");
        Ok(table)
    };
    if normalize(&printed)? != normalize(&packaged)? {
        return Err(format!(
            "{} describes itself as\n{printed}\nbut is packaged as\n{packaged}",
            exe.display()
        )
        .into());
    }
    Ok(())
}

/// A `.tar.gz` of `files` (path, contents, mode), the same bytes for the same files on every
/// machine: sorted, without times, owners or OS marker.
fn tar_gz(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let gzip = GzBuilder::new()
        .mtime(0)
        // "Unknown", so the archive is the same whatever system builds it.
        .operating_system(255)
        .write(Vec::new(), Compression::best());
    let mut tar = tar::Builder::new(gzip);
    let mut files = files.to_vec();
    files.sort_by(|a, b| a.0.cmp(b.0));
    for (path, data, mode) in files {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        tar.append_data(&mut header, path, data)
            .expect("writing to memory does not fail");
    }
    tar.into_inner()
        .and_then(|gzip| gzip.finish())
        .expect("writing to memory does not fail")
}
