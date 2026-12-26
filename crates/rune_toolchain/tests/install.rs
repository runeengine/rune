//! Installing from a signed mirror on disk (`file://`), laid out as a distribution server.

use rune_toolchain::{
    Archive, Dist, Error, Index, IndexSource, IndexVersion, Server, TARGET, Toolchains,
};
use semver::{Version, VersionReq};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A mirror being built: archives are added, then the index is written and signed.
struct Mirror {
    dir: tempfile::TempDir,
    keys: minisign::KeyPair,
    versions: Vec<IndexVersion>,
}

/// A `.tar.gz` holding `files` (path, contents).
fn tar_gz(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (path, contents) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(contents.len() as u64);
        header.set_mode(0o755);
        header.set_entry_type(tar::EntryType::Regular);
        builder.append_data(&mut header, path, *contents).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// The archive of a well-formed toolchain for `version`.
fn runtime_archive(version: &str) -> Vec<u8> {
    let metadata = rune_toolchain::runtime_metadata(&version.parse().unwrap(), "rune-rt");
    tar_gz(&[
        ("toolchain.toml", metadata.as_bytes()),
        ("rune-rt", b"not really a runtime"),
    ])
}

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl Mirror {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            keys: minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
                .unwrap(),
            versions: Vec::new(),
        }
    }

    /// Adds `version` with `data` as its archive for this target.
    fn add(&mut self, version: &str, data: &[u8]) -> &mut IndexVersion {
        let file = format!("rune-runtime-{version}-{TARGET}.tar.gz");
        let dir = self.dir.path().join("runtime").join(version);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(&file), data).unwrap();
        let archive = Archive {
            file,
            sha256: sha256(data),
            size: data.len() as u64,
        };
        self.versions.push(IndexVersion {
            version: version.parse().unwrap(),
            contracts: vec![1],
            yanked: false,
            targets: BTreeMap::from([(TARGET.to_owned(), archive)]),
        });
        self.versions.last_mut().unwrap()
    }

    fn add_runtime(&mut self, version: &str) -> &mut IndexVersion {
        self.add(version, &runtime_archive(version))
    }

    /// Writes `index.json`, signed with this mirror's key.
    fn publish(&self) {
        let index = Index {
            format: 1,
            versions: self.versions.clone(),
        };
        self.publish_raw(&serde_json::to_vec_pretty(&index).unwrap());
    }

    fn publish_raw(&self, index: &[u8]) {
        let dir = self.dir.path().join("runtime");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.json"), index).unwrap();
        let signature =
            minisign::sign(Some(&self.keys.pk), &self.keys.sk, index, None, None).unwrap();
        std::fs::write(dir.join("index.json.sig"), signature.to_string()).unwrap();
    }

    fn server(&self) -> Server {
        Server::Mirror(
            url::Url::from_directory_path(self.dir.path())
                .unwrap()
                .to_string(),
        )
    }

    fn public_key(&self) -> String {
        self.keys.pk.to_base64()
    }

    fn dist(&self) -> Dist {
        Dist::new(self.server(), &[self.public_key()]).unwrap()
    }

    fn archive_path(&self, version: &str) -> PathBuf {
        self.dir
            .path()
            .join("runtime")
            .join(version)
            .join(format!("rune-runtime-{version}-{TARGET}.tar.gz"))
    }
}

fn req(requirement: &str) -> VersionReq {
    requirement.parse().unwrap()
}

/// Installs the version `requirement` picks from `mirror` into `toolchains`.
fn install(
    mirror: &Mirror,
    toolchains: &Toolchains,
    requirement: &str,
) -> Result<rune_toolchain::Installation, Error> {
    let dist = mirror.dist();
    let index = dist.index()?;
    let (version, archive) = index
        .select(&req(requirement), TARGET)
        .expect("a version matches");
    toolchains.install(&dist, version, archive)
}

/// Every entry of `dir`: what an install left behind.
fn entries(dir: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<_> = read
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn installs_the_newest_matching_version() {
    let mut mirror = Mirror::new();
    mirror.add_runtime("0.3.1");
    mirror.add_runtime("0.3.2");
    mirror.add_runtime("0.4.0");
    mirror.publish();
    let home = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(home.path().join("toolchains"));

    let installation = install(&mirror, &toolchains, "0.3").unwrap();
    assert!(!installation.already_installed);
    assert_eq!(installation.toolchain.version, Version::new(0, 3, 2));
    assert_eq!(installation.toolchain.contracts, [1]);
    assert!(installation.toolchain.executable.is_file());
    assert_eq!(entries(toolchains.root()), ["0.3.2"]);
    assert_eq!(
        toolchains.get(&Version::new(0, 3, 2)).unwrap(),
        Some(installation.toolchain.clone())
    );

    // Installing again downloads nothing: even with the archive gone.
    std::fs::remove_file(mirror.archive_path("0.3.2")).unwrap();
    let again = install(&mirror, &toolchains, "0.3").unwrap();
    assert!(again.already_installed);
    assert_eq!(again.toolchain, installation.toolchain);
}

#[test]
fn selects_like_a_resolver() {
    let mut mirror = Mirror::new();
    mirror.add_runtime("0.3.1");
    mirror.add_runtime("0.3.2").yanked = true;
    mirror.add_runtime("0.3.3").contracts = vec![9];
    mirror.add_runtime("0.4.0").targets.clear();
    mirror.publish();
    let index = mirror.dist().index().unwrap();
    let picked = |requirement: &str| {
        index
            .select(&req(requirement), TARGET)
            .map(|(version, _)| version.version.to_string())
    };

    // 0.3.3 speaks no contract this front does, 0.3.2 is yanked.
    assert_eq!(picked("0.3").as_deref(), Some("0.3.1"));
    // A yanked version only when pinned exactly.
    assert_eq!(picked("=0.3.2").as_deref(), Some("0.3.2"));
    assert_eq!(picked("=0.3.3"), None);
    // No archive for this target.
    assert_eq!(picked("0.4"), None);
    assert_eq!(
        index
            .select(&req("0.3"), "no-such-target")
            .map(|(version, _)| version.version.to_string()),
        None
    );
}

#[test]
fn trusts_only_signed_indexes() {
    let mut mirror = Mirror::new();
    mirror.add_runtime("0.3.1");
    mirror.publish();

    // No keys.
    let no_keys = Dist::new::<&str>(mirror.server(), &[]).unwrap();
    assert!(matches!(no_keys.index(), Err(Error::NoTrustedKeys)));

    // Another key.
    let other =
        minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519).unwrap();
    let untrusted = Dist::new(mirror.server(), &[other.pk.to_base64()]).unwrap();
    assert!(matches!(untrusted.index(), Err(Error::Signature { .. })));

    // Both keys: one of them signed it.
    let both = Dist::new(
        mirror.server(),
        &[other.pk.to_base64(), mirror.public_key()],
    )
    .unwrap();
    assert!(both.index().is_ok());

    // The index changed after it was signed.
    let path = mirror.dir.path().join("runtime/index.json");
    let mut tampered = std::fs::read(&path).unwrap();
    tampered.extend_from_slice(b"\n");
    std::fs::write(&path, tampered).unwrap();
    assert!(matches!(
        mirror.dist().index(),
        Err(Error::Signature { .. })
    ));

    // No signature at all.
    std::fs::remove_file(mirror.dir.path().join("runtime/index.json.sig")).unwrap();
    assert!(matches!(mirror.dist().index(), Err(Error::Download { .. })));

    assert!(matches!(
        Dist::new(mirror.server(), &["not a key"]),
        Err(Error::InvalidKey(_))
    ));
}

#[test]
fn rejects_indexes_it_cannot_read() {
    let mirror = Mirror::new();
    mirror.publish_raw(br#"{"format": 2, "versions": []}"#);
    assert!(matches!(mirror.dist().index(), Err(Error::Index { .. })));

    // Signed, but naming a file that would leave the mirror's directory.
    mirror.publish_raw(
        format!(
            r#"{{"format": 1, "versions": [{{"version": "0.3.1", "contracts": [1],
               "targets": {{"{TARGET}": {{"file": "../x.tar.gz", "sha256": "{}", "size": 1}}}}}}]}}"#,
            "0".repeat(64)
        )
        .as_bytes(),
    );
    assert!(matches!(mirror.dist().index(), Err(Error::Index { .. })));
}

#[test]
fn rejects_archives_that_do_not_match_the_index() {
    let mut mirror = Mirror::new();
    mirror.add_runtime("0.3.1");
    mirror.publish();
    let home = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(home.path().join("toolchains"));

    // Replaced on the mirror by an archive of the same size.
    let path = mirror.archive_path("0.3.1");
    let mut data = std::fs::read(&path).unwrap();
    let last = data.len() - 1;
    data[last] ^= 0xff;
    std::fs::write(&path, &data).unwrap();
    assert!(matches!(
        install(&mirror, &toolchains, "0.3"),
        Err(Error::Archive { message, .. }) if message.contains("SHA-256")
    ));

    // Larger than the index says.
    data.push(0);
    std::fs::write(&path, &data).unwrap();
    assert!(matches!(
        install(&mirror, &toolchains, "0.3"),
        Err(Error::Archive { message, .. }) if message.contains("bytes")
    ));

    // Nothing was installed or left behind.
    assert!(entries(toolchains.root()).is_empty());
}

#[test]
fn rejects_archives_that_are_not_the_toolchain() {
    let cases: Vec<(&str, Vec<u8>)> = vec![
        // Its toolchain.toml describes another version.
        ("0.3.1", runtime_archive("0.3.9")),
        // No executable.
        (
            "0.3.1",
            tar_gz(&[(
                "toolchain.toml",
                rune_toolchain::runtime_metadata(&Version::new(0, 3, 1), "rune-rt").as_bytes(),
            )]),
        ),
        // No toolchain.toml.
        ("0.3.1", tar_gz(&[("rune-rt", b"runtime")])),
        // Not an archive.
        ("0.3.1", b"not gzip".to_vec()),
    ];
    for (version, data) in cases {
        let mut mirror = Mirror::new();
        mirror.add(version, &data);
        mirror.publish();
        let home = tempfile::tempdir().unwrap();
        let toolchains = Toolchains::new(home.path().join("toolchains"));

        let result = install(&mirror, &toolchains, version);
        assert!(result.is_err(), "{result:?}");
        assert_eq!(entries(toolchains.root()), Vec::<String>::new());
    }
}

#[test]
fn rejects_contracts_the_index_did_not_list() {
    let mut mirror = Mirror::new();
    // The index says the runtime speaks 1 and 2; its toolchain.toml says only 1.
    mirror.add_runtime("0.3.1").contracts = vec![1, 2];
    mirror.publish();
    let home = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(home.path().join("toolchains"));

    assert!(matches!(
        install(&mirror, &toolchains, "0.3"),
        Err(Error::Archive { message, .. }) if message.contains("contracts")
    ));
    assert!(entries(toolchains.root()).is_empty());
}

#[test]
fn refuses_entries_outside_the_toolchain() {
    // A path with `..`, written into the header by hand: tar's builder refuses it.
    let mut header = tar::Header::new_old();
    let name = b"../evil";
    header.as_old_mut().name[..name.len()].copy_from_slice(name);
    header.set_size(4);
    header.set_mode(0o644);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_cksum();
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    builder.append(&header, &b"evil"[..]).unwrap();
    let data = builder.into_inner().unwrap().finish().unwrap();

    let home = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(home.path().join("toolchains"));
    let result = toolchains.install_archive(&Version::new(0, 3, 1), &data, "evil.tar.gz");
    assert!(matches!(result, Err(Error::Archive { .. })), "{result:?}");
    assert!(!home.path().join("evil").exists());
    assert!(entries(toolchains.root()).is_empty());
}

/// The versions an index lists.
fn versions(index: &Index) -> Vec<String> {
    index
        .versions
        .iter()
        .map(|version| version.version.to_string())
        .collect()
}

const HOUR: Duration = Duration::from_secs(60 * 60);

#[test]
fn caches_the_index() {
    let mut mirror = Mirror::new();
    mirror.add_runtime("0.3.1");
    mirror.publish();
    let home = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(home.path().join("toolchains"));
    let dist = mirror.dist();
    assert_eq!(dist.cached_index(&toolchains), None);

    let first = dist.index_cached(&toolchains, HOUR).unwrap();
    assert_eq!(dist.cached_index(&toolchains), Some(first.index.clone()));
    assert!(matches!(first.source, IndexSource::Downloaded));
    assert_eq!(versions(&first.index), ["0.3.1"]);
    // Kept under the toolchains, and never taken for one.
    assert_eq!(entries(toolchains.root()), ["index"]);
    assert!(toolchains.list().unwrap().is_empty());

    // A newer index is not downloaded while the cached one is recent enough.
    mirror.add_runtime("0.3.2");
    mirror.publish();
    let cached = dist.index_cached(&toolchains, HOUR).unwrap();
    assert!(matches!(cached.source, IndexSource::Cached));
    assert_eq!(versions(&cached.index), ["0.3.1"]);

    let fresh = dist.index_cached(&toolchains, Duration::ZERO).unwrap();
    assert!(matches!(fresh.source, IndexSource::Downloaded));
    assert_eq!(versions(&fresh.index), ["0.3.1", "0.3.2"]);
    let cached = dist.index_cached(&toolchains, HOUR).unwrap();
    assert_eq!(versions(&cached.index), ["0.3.1", "0.3.2"]);
}

#[test]
fn falls_back_to_the_cached_index() {
    let mut mirror = Mirror::new();
    mirror.add_runtime("0.3.1");
    let home = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(home.path().join("toolchains"));
    let dist = mirror.dist();

    // Nothing cached and nothing to download.
    assert!(matches!(
        dist.index_cached(&toolchains, HOUR),
        Err(Error::Download { .. })
    ));

    mirror.publish();
    dist.index_cached(&toolchains, HOUR).unwrap();
    std::fs::remove_file(mirror.dir.path().join("runtime/index.json")).unwrap();
    let stale = dist.index_cached(&toolchains, Duration::ZERO).unwrap();
    assert!(matches!(
        stale.source,
        IndexSource::Stale(Error::Download { .. })
    ));
    assert_eq!(versions(&stale.index), ["0.3.1"]);
}

#[test]
fn uses_only_a_cache_from_the_same_server_and_keys() {
    let mut mirror = Mirror::new();
    mirror.add_runtime("0.3.1");
    mirror.publish();
    let mut other = Mirror::new();
    other.add_runtime("0.4.0");
    other.publish();
    let home = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(home.path().join("toolchains"));
    mirror.dist().index_cached(&toolchains, HOUR).unwrap();

    // Another server: its own index, not the cached one.
    let index = other.dist().index_cached(&toolchains, HOUR).unwrap();
    assert!(matches!(index.source, IndexSource::Downloaded));
    assert_eq!(versions(&index.index), ["0.4.0"]);

    // The same server, no longer trusting the key that signed the cached index.
    let distrusting = Dist::new(mirror.server(), &[other.public_key()]).unwrap();
    assert!(matches!(
        distrusting.index_cached(&toolchains, HOUR),
        Err(Error::Signature { .. })
    ));

    // A cached index changed on disk no longer verifies, and is downloaded again.
    mirror.dist().index_cached(&toolchains, HOUR).unwrap();
    let cached = toolchains.root().join("index/index.json");
    let mut data = std::fs::read(&cached).unwrap();
    data.push(b' ');
    std::fs::write(&cached, data).unwrap();
    let index = mirror.dist().index_cached(&toolchains, HOUR).unwrap();
    assert!(matches!(index.source, IndexSource::Downloaded));
}

#[test]
fn official_and_mirror_urls() {
    let version = Version::new(0, 3, 2);
    let archive = Archive {
        file: format!("rune-runtime-0.3.2-{TARGET}.tar.gz"),
        sha256: "0".repeat(64),
        size: 1,
    };
    assert_eq!(
        Server::Official.index_url(),
        "https://dist.runeengine.org/runtime/index.json"
    );
    assert_eq!(
        Server::Official.archive_url(&version, &archive),
        format!(
            "https://github.com/runeengine/rune/releases/download/v0.3.2/rune-runtime-0.3.2-{TARGET}.tar.gz"
        )
    );
    let mirror = Server::Mirror("https://mirror.example/rune/".into());
    assert_eq!(
        mirror.signature_url(),
        "https://mirror.example/rune/runtime/index.json.sig"
    );
    assert_eq!(
        mirror.archive_url(&version, &archive),
        format!("https://mirror.example/rune/runtime/0.3.2/rune-runtime-0.3.2-{TARGET}.tar.gz")
    );
}

#[test]
fn official_keys_are_distinct_valid_keys() {
    assert!(
        rune_toolchain::OFFICIAL_KEYS.len() >= 2,
        "a backup key is kept besides the primary"
    );
    assert!(rune_toolchain::TrustedKeys::new(rune_toolchain::OFFICIAL_KEYS).is_ok());
    let mut keys = rune_toolchain::OFFICIAL_KEYS.to_vec();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), rune_toolchain::OFFICIAL_KEYS.len());
}
