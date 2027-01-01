//! `cargo xtask keygen`, `publish-index` and `yank`: the signed index of runtimes.

use crate::Result;
use crate::package::Fragment;
use rune_toolchain::{
    ARCHIVE_SIGNATURE_EXTENSION, Index, IndexVersion, OFFICIAL_KEYS, TrustedKeys,
    archive_signature_comment, trusted_keys_from_env,
};
use semver::Version;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Environment variable holding the password of an encrypted signing key. Keys are never
/// asked for interactively, so that the tasks can run in CI.
pub const KEY_PASSWORD_ENV: &str = "RUNE_DIST_KEY_PASSWORD";

/// A key that signs the index.
pub struct SigningKey {
    pub public: minisign::PublicKey,
    secret: minisign::SecretKey,
}

impl SigningKey {
    /// Reads the secret key at `path`, decrypting it with [`KEY_PASSWORD_ENV`] if that is
    /// set.
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_with(path, std::env::var(KEY_PASSWORD_ENV).ok())
    }

    /// Reads the secret key at `path`, encrypted with `password`, or unencrypted if `None`.
    pub fn load_with(path: &Path, password: Option<String>) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let key_box = minisign::SecretKeyBox::from_string(&text)?;
        let secret = match password {
            Some(password) => key_box.into_secret_key(Some(password)),
            None => key_box.into_unencrypted_secret_key(),
        }
        .map_err(|e| {
            format!(
                "cannot read the signing key {}: {e} (set {KEY_PASSWORD_ENV} for an encrypted key)",
                path.display()
            )
        })?;
        let public = minisign::PublicKey::from_secret_key(&secret)?;
        Ok(Self { public, secret })
    }

    /// The public key, base64, as `OFFICIAL_KEYS` and `RUNE_DIST_TRUSTED_KEYS` list them.
    pub fn public_base64(&self) -> String {
        self.public.to_base64()
    }

    /// Fails unless this is one of [`OFFICIAL_KEYS`], which every front trusts: what another
    /// key signs is refused by all of them, and a published release cannot be signed again.
    pub fn require_official(&self) -> Result<()> {
        let public = self.public_base64();
        if OFFICIAL_KEYS.contains(&public.as_str()) {
            return Ok(());
        }
        Err(format!(
            "the signing key is not an official one: its public key is {public}, and fronts \
             trust {}",
            OFFICIAL_KEYS.join(", ")
        )
        .into())
    }

    /// The minisign signature of `data`, as `index.json.sig` holds it.
    pub fn sign(&self, data: &[u8]) -> Result<String> {
        self.sign_with(data, "rune runtime index", None)
    }

    /// The minisign signature of a runtime archive, its `.minisig`, whose trusted comment
    /// says which version and target it holds.
    pub fn sign_archive(&self, data: &[u8], version: &Version, target: &str) -> Result<String> {
        let comment = archive_signature_comment(version, target);
        self.sign_with(data, "rune runtime archive", Some(&comment))
    }

    fn sign_with(
        &self,
        data: &[u8],
        untrusted_comment: &str,
        trusted_comment: Option<&str>,
    ) -> Result<String> {
        let signature = minisign::sign(
            Some(&self.public),
            &self.secret,
            data,
            trusted_comment,
            Some(untrusted_comment),
        )?;
        Ok(signature.to_string())
    }
}

/// Files written by [`keygen`].
pub struct GeneratedKey {
    pub secret_path: PathBuf,
    pub public_path: PathBuf,
    pub public_base64: String,
}

/// Makes a new Ed25519 signing key in `out`: `index.key` (secret, encrypted with `password`
/// if given) and `index.pub` (the public key, base64). Existing files are not replaced.
pub fn keygen(out: &Path, password: Option<String>) -> Result<GeneratedKey> {
    let algorithm = minisign::KeyAlgorithm::Ed25519;
    let pair = match password {
        Some(password) => minisign::KeyPair::generate_encrypted_keypair(algorithm, Some(password))?,
        None => minisign::KeyPair::generate_unencrypted_keypair(algorithm)?,
    };
    std::fs::create_dir_all(out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
    let secret_path = out.join("index.key");
    let public_path = out.join("index.pub");
    for path in [&secret_path, &public_path] {
        if path.exists() {
            return Err(format!("{} already exists", path.display()).into());
        }
    }
    let secret_box = pair.sk.to_box(Some("rune runtime index signing key"))?;
    std::fs::write(&secret_path, secret_box.to_string())
        .map_err(|e| format!("cannot write {}: {e}", secret_path.display()))?;
    let public_base64 = pair.pk.to_base64();
    std::fs::write(&public_path, format!("{public_base64}\n"))
        .map_err(|e| format!("cannot write {}: {e}", public_path.display()))?;
    Ok(GeneratedKey {
        secret_path,
        public_path,
        public_base64,
    })
}

/// The index published in `dir`, laid out as a server serves it (`<dir>/runtime/index.json`
/// and `index.json.sig`): a checkout of the official index's `dist-index` branch, or a mirror.
/// Checked as a front checks it, against the keys a front trusts
/// ([`trusted_keys_from_env`]) and `key`, which may be new.
pub fn current_index(dir: &Path, key: &SigningKey) -> Result<Index> {
    let index_path = dir.join("runtime").join("index.json");
    let signature_path = dir.join("runtime").join("index.json.sig");
    let read = |path: &Path| {
        std::fs::read(path).map_err(|e| {
            format!(
                "cannot read {}: {e} (pass --new to start an index)",
                path.display()
            )
        })
    };
    let data = read(&index_path)?;
    let signature = read(&signature_path)?;
    let mut keys = trusted_keys_from_env();
    keys.push(key.public_base64());
    Ok(TrustedKeys::new(&keys)?.verify(
        &data,
        &index_path.display().to_string(),
        &signature,
        &signature_path.display().to_string(),
    )?)
}

/// An index with no versions, for the first release.
pub fn empty_index() -> Index {
    Index {
        format: rune_toolchain::INDEX_FORMAT,
        versions: Vec::new(),
    }
}

/// The fragments (`*.tar.gz.json`) in `dir`, written by `package-runtime`, with the archives
/// next to them, checked against what the fragments record.
pub fn read_fragments(dir: &Path) -> Result<Vec<(Fragment, PathBuf)>> {
    let mut fragments = Vec::new();
    let entries =
        std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry?.path();
        if !path.to_string_lossy().ends_with(".tar.gz.json") {
            continue;
        }
        let fragment: Fragment = serde_json::from_slice(&std::fs::read(&path)?)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let archive_path = dir.join(&fragment.archive.file);
        let data = std::fs::read(&archive_path)
            .map_err(|e| format!("cannot read {}: {e}", archive_path.display()))?;
        fragment.archive.check(&data).map_err(|message| {
            format!(
                "{} does not match {}: {message}",
                archive_path.display(),
                path.display()
            )
        })?;
        fragments.push((fragment, archive_path));
    }
    fragments.sort_by(|a, b| a.0.target.cmp(&b.0.target));
    Ok(fragments)
}

/// Adds the version `fragments` describe, one per target, to `index`. Published versions are
/// never replaced.
pub fn add_version(index: &mut Index, fragments: &[Fragment]) -> Result<Version> {
    let Some(first) = fragments.first() else {
        return Err("no packaged runtimes to publish".into());
    };
    let mut targets = BTreeMap::new();
    for fragment in fragments {
        if fragment.version != first.version {
            return Err(format!(
                "packaged runtimes of two versions: {} and {}",
                first.version, fragment.version
            )
            .into());
        }
        if fragment.contracts != first.contracts {
            return Err(format!(
                "{} for {} speaks contracts {:?}, for {} {:?}",
                first.version, first.target, first.contracts, fragment.target, fragment.contracts
            )
            .into());
        }
        if targets
            .insert(fragment.target.clone(), fragment.archive.clone())
            .is_some()
        {
            return Err(format!(
                "{} is packaged twice for {}",
                first.version, fragment.target
            )
            .into());
        }
    }
    if index.versions.iter().any(|v| v.version == first.version) {
        return Err(format!(
            "{} is already published; published versions are never replaced, only yanked",
            first.version
        )
        .into());
    }
    index.versions.push(IndexVersion {
        version: first.version.clone(),
        contracts: first.contracts.clone(),
        yanked: false,
        targets,
    });
    index.versions.sort_by(|a, b| a.version.cmp(&b.version));
    Ok(first.version.clone())
}

/// Marks `version` yanked, or not.
pub fn set_yanked(index: &mut Index, version: &Version, yanked: bool) -> Result<()> {
    let entry = index
        .versions
        .iter_mut()
        .find(|v| v.version == *version)
        .ok_or_else(|| format!("{version} is not published"))?;
    entry.yanked = yanked;
    Ok(())
}

/// Writes `index` and its signature to `<out>/runtime/index.json` and `index.json.sig`, as
/// a server serves them.
pub fn write_signed(index: &Index, key: &SigningKey, out: &Path) -> Result<PathBuf> {
    // Never sign an index that fronts would refuse.
    index.validate()?;
    let dir = out.join("runtime");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let mut json = serde_json::to_vec_pretty(index)?;
    json.push(b'\n');
    let signature = key.sign(&json)?;
    let index_path = dir.join("index.json");
    std::fs::write(&index_path, &json)
        .map_err(|e| format!("cannot write {}: {e}", index_path.display()))?;
    std::fs::write(dir.join("index.json.sig"), signature)?;
    Ok(index_path)
}

/// The path of the signature of the archive at `path`: `<archive>.minisig`.
pub fn archive_signature_path(path: &Path) -> PathBuf {
    let mut signature = path.as_os_str().to_owned();
    signature.push(format!(".{ARCHIVE_SIGNATURE_EXTENSION}"));
    PathBuf::from(signature)
}

/// Signs each archive with `key`, next to it (see [`archive_signature_path`]), for
/// installing without the index. Returns the signatures' paths.
pub fn sign_archives(fragments: &[(Fragment, PathBuf)], key: &SigningKey) -> Result<Vec<PathBuf>> {
    let mut signatures = Vec::new();
    for (fragment, path) in fragments {
        let data = std::fs::read(path)?;
        let signature = key.sign_archive(&data, &fragment.version, &fragment.target)?;
        let signature_path = archive_signature_path(path);
        std::fs::write(&signature_path, signature)?;
        signatures.push(signature_path);
    }
    Ok(signatures)
}

/// Copies archives, and their signatures, into `<out>/runtime/<version>/`, where a mirror
/// serves them.
pub fn copy_archives(fragments: &[(Fragment, PathBuf)], out: &Path) -> Result<()> {
    for (fragment, path) in fragments {
        let dir = out.join("runtime").join(fragment.version.to_string());
        std::fs::create_dir_all(&dir)?;
        for (from, name) in [
            (path.clone(), fragment.archive.file.clone()),
            (
                archive_signature_path(path),
                format!("{}.{ARCHIVE_SIGNATURE_EXTENSION}", fragment.archive.file),
            ),
        ] {
            std::fs::copy(&from, dir.join(name))
                .map_err(|e| format!("cannot copy {}: {e}", from.display()))?;
        }
    }
    Ok(())
}
