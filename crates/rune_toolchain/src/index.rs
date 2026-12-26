//! The index of a distribution server: every runtime version, signed as a whole, and the
//! archives of each, by file name, SHA-256 and size, never by URL.
//!
//! Reading, checking and selecting from it needs no network, so that tools that write or
//! check an index (packaging, mirrors) use the same code as the front that installs from it.

use crate::{Error, SUPPORTED_CONTRACTS};
use semver::{Op, Version, VersionReq};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Format version of the index this front reads.
pub const INDEX_FORMAT: u32 = 1;

/// The target this front was built for, such as `x86_64-pc-windows-msvc`: it installs
/// runtimes built for the same one.
pub const TARGET: &str = env!("RUNE_TOOLCHAIN_TARGET");

/// Environment variable adding public keys (minisign, base64, separated by commas or
/// whitespace) trusted to sign the index, besides [`OFFICIAL_KEYS`].
pub const TRUSTED_KEYS_ENV: &str = "RUNE_DIST_TRUSTED_KEYS";

/// Public keys (minisign, base64) that sign the official index and archives.
///
/// More than one, so that a lost or replaced key does not leave published fronts unable to
/// check releases: the primary key signs in the protected CI environment, and a backup key,
/// kept offline and never in CI, takes over if the primary is lost. A new key is added here,
/// and fronts with it released, before anything is signed with it; a key is removed only once
/// nothing still to be checked is signed with it.
pub const OFFICIAL_KEYS: &[&str] = &[
    // Primary (key ID 936591EAD0A07B5F): signs releases, kept in the protected CI environment.
    "RWRfe6DQ6pFlkxlbhekjAMBfKfxFPwuZXiNkM3t7w2iX6h+14zDqxOto",
    // Backup (key ID 0FEB78FC3183F61C): kept offline, never in CI.
    "RWQc9oMx/HjrD58zrJ/l8WIdFY7RdJf9/XupE/9cIUnLID6XfHOqboTX",
];

/// The public keys a front trusts: [`OFFICIAL_KEYS`] and those [`TRUSTED_KEYS_ENV`] adds.
pub fn trusted_keys_from_env() -> Vec<String> {
    let extra = std::env::var(TRUSTED_KEYS_ENV).unwrap_or_default();
    OFFICIAL_KEYS
        .iter()
        .copied()
        .chain(extra.split(|c: char| c == ',' || c.is_whitespace()))
        .filter(|key| !key.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Every runtime version a server distributes. Signed as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// Format version of the index, [`INDEX_FORMAT`] for this front.
    pub format: u32,
    pub versions: Vec<IndexVersion>,
}

/// One runtime version in an [`Index`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexVersion {
    pub version: Version,
    /// Versions of the front to runtime contract it speaks, as in its `toolchain.toml`.
    pub contracts: Vec<u32>,
    /// Yanked versions are not picked by a version range, only when pinned exactly.
    #[serde(default)]
    pub yanked: bool,
    /// Its archive for each target, by target triple.
    pub targets: BTreeMap<String, Archive>,
}

/// An archive of one runtime version for one target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archive {
    /// File name, such as `rune-runtime-0.3.2-x86_64-pc-windows-msvc.tar.gz`.
    pub file: String,
    /// SHA-256 of the archive, 64 lowercase hex digits.
    pub sha256: String,
    /// Size of the archive in bytes.
    pub size: u64,
}

impl Archive {
    /// The entry for `data`, an archive named `file`.
    pub fn of(file: impl Into<String>, data: &[u8]) -> Self {
        Self {
            file: file.into(),
            sha256: sha256_hex(data),
            size: data.len() as u64,
        }
    }

    /// Checks that `data` is this archive: its size and SHA-256.
    pub fn check(&self, data: &[u8]) -> Result<(), String> {
        if data.len() as u64 != self.size {
            return Err(format!(
                "expected {} bytes, got {}{}",
                self.size,
                data.len(),
                if data.len() as u64 > self.size {
                    " or more"
                } else {
                    ""
                }
            ));
        }
        let sha256 = sha256_hex(data);
        if sha256 != self.sha256 {
            return Err(format!(
                "SHA-256 {sha256} does not match the index ({})",
                self.sha256
            ));
        }
        Ok(())
    }
}

fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl IndexVersion {
    /// Whether this front can start the runtime.
    pub fn is_supported(&self) -> bool {
        self.contracts
            .iter()
            .any(|contract| SUPPORTED_CONTRACTS.contains(contract))
    }
}

impl Index {
    /// The newest version matching `requirement` that has an archive for `target` and that
    /// this front can start. Yanked versions are skipped unless `requirement` pins one
    /// exactly (`=0.3.2`), as a project that needs that release asks.
    pub fn select(
        &self,
        requirement: &VersionReq,
        target: &str,
    ) -> Option<(&IndexVersion, &Archive)> {
        let candidates = || {
            self.versions.iter().filter_map(|version| {
                let archive = version.targets.get(target)?;
                (requirement.matches(&version.version) && version.is_supported())
                    .then_some((version, archive))
            })
        };
        let newest = candidates()
            .filter(|(version, _)| !version.yanked)
            .max_by(|(a, _), (b, _)| a.version.cmp(&b.version));
        newest.or_else(|| {
            let pinned = exact_version(requirement)?;
            candidates().find(|(version, _)| version.version == pinned)
        })
    }

    /// Checks what fronts rely on: the format, and archive file names and hashes that are
    /// safe to put in paths and URLs.
    pub fn validate(&self) -> Result<(), String> {
        if self.format != INDEX_FORMAT {
            return Err(format!(
                "index format {} is not supported (this rune reads format {INDEX_FORMAT}); \
                 update rune",
                self.format
            ));
        }
        for version in &self.versions {
            for (target, archive) in &version.targets {
                let file_ok = !archive.file.starts_with('.')
                    && !archive.file.is_empty()
                    && archive
                        .file
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
                if !file_ok {
                    return Err(format!(
                        "{} for {target}: invalid file name `{}`",
                        version.version, archive.file
                    ));
                }
                if !is_sha256(&archive.sha256) {
                    return Err(format!(
                        "{} for {target}: invalid SHA-256 `{}`",
                        version.version, archive.sha256
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The version `requirement` pins exactly, as in `=0.3.2`.
fn exact_version(requirement: &VersionReq) -> Option<Version> {
    let [comparator] = requirement.comparators.as_slice() else {
        return None;
    };
    if comparator.op != Op::Exact {
        return None;
    }
    Some(Version {
        major: comparator.major,
        minor: comparator.minor?,
        patch: comparator.patch?,
        pre: comparator.pre.clone(),
        build: Default::default(),
    })
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Public keys trusted to sign an index.
pub struct TrustedKeys {
    keys: Vec<minisign_verify::PublicKey>,
}

impl TrustedKeys {
    /// `keys`: minisign public keys, base64.
    pub fn new<S: AsRef<str>>(keys: &[S]) -> Result<Self, Error> {
        let keys = keys
            .iter()
            .map(|key| {
                minisign_verify::PublicKey::from_base64(key.as_ref().trim())
                    .map_err(|e| Error::InvalidKey(format!("`{}`: {e}", key.as_ref())))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self { keys })
    }

    /// The keys a front trusts (see [`trusted_keys_from_env`]).
    pub fn from_env() -> Result<Self, Error> {
        Self::new(&trusted_keys_from_env())
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Checks that `signature` (an `index.json.sig`) signs `data` (an `index.json`) with one
    /// of the keys, and reads the index. `index_name` and `signature_name` say where they
    /// came from, for errors.
    pub fn verify(
        &self,
        data: &[u8],
        index_name: &str,
        signature: &[u8],
        signature_name: &str,
    ) -> Result<Index, Error> {
        self.check(data, signature, signature_name, "the index")?;
        let invalid = |message: String| Error::Index {
            url: index_name.to_owned(),
            message,
        };
        let index: Index = serde_json::from_slice(data).map_err(|e| invalid(e.to_string()))?;
        index.validate().map_err(invalid)?;
        Ok(index)
    }

    /// Checks that `signature` (an archive's `.minisig`) signs `data` (the archive) with one
    /// of the keys, and reads what its trusted comment says the archive holds (see
    /// [`archive_signature_comment`]). `signature_name` says where it came from, for errors.
    ///
    /// For installing without an index, such as on a machine without network access: the
    /// signature stands in for the index's SHA-256.
    pub fn verify_archive(
        &self,
        data: &[u8],
        signature: &[u8],
        signature_name: &str,
    ) -> Result<SignedArchive, Error> {
        let signature = self.check(data, signature, signature_name, "the archive")?;
        let comment = signature.trusted_comment();
        parse_archive_signature_comment(comment).ok_or_else(|| Error::Signature {
            url: signature_name.to_owned(),
            message: format!("it does not sign a runtime archive (`{comment}`)"),
        })
    }

    /// Checks that `signature` signs `data` with one of the keys. `what` names `data` in
    /// errors.
    fn check(
        &self,
        data: &[u8],
        signature: &[u8],
        signature_name: &str,
        what: &str,
    ) -> Result<minisign_verify::Signature, Error> {
        if self.keys.is_empty() {
            return Err(Error::NoTrustedKeys);
        }
        let bad_signature = |message: String| Error::Signature {
            url: signature_name.to_owned(),
            message,
        };
        let signature = std::str::from_utf8(signature)
            .map_err(|_| bad_signature("not UTF-8".into()))
            .and_then(|text| {
                minisign_verify::Signature::decode(text).map_err(|e| bad_signature(e.to_string()))
            })?;
        let mut last_error = None;
        let verified = self
            .keys
            .iter()
            .any(|key| match key.verify(data, &signature, false) {
                Ok(()) => true,
                Err(e) => {
                    last_error = Some(e);
                    false
                }
            });
        if !verified {
            return Err(bad_signature(format!(
                "{what} is not signed by a trusted key ({})",
                last_error.map_or_else(String::new, |e| e.to_string())
            )));
        }
        Ok(signature)
    }
}

/// Extension of an archive's own signature, published next to it: `<archive>.minisig`.
pub const ARCHIVE_SIGNATURE_EXTENSION: &str = "minisig";

/// What a signed archive holds, from its signature's trusted comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedArchive {
    pub version: Version,
    pub target: String,
}

/// The trusted comment an archive is signed with: `rune-runtime <version> <target>`. It is
/// signed too, so that a signed archive cannot be passed off as another version or target.
pub fn archive_signature_comment(version: &Version, target: &str) -> String {
    format!("rune-runtime {version} {target}")
}

fn parse_archive_signature_comment(comment: &str) -> Option<SignedArchive> {
    let mut words = comment.split(' ');
    if words.next()? != "rune-runtime" {
        return None;
    }
    let version = Version::parse(words.next()?).ok()?;
    let target = words.next()?.to_owned();
    if target.is_empty() || words.next().is_some() {
        return None;
    }
    Some(SignedArchive { version, target })
}
