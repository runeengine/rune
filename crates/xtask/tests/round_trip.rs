//! What the release tasks publish is what a front installs: packaged, published to a mirror
//! directory, then installed with `rune_toolchain`, as `rune toolchain install` does.

use rune_toolchain::{Dist, Error, Server, Toolchains, TrustedKeys};
use semver::{Version, VersionReq};
use std::path::Path;
use xtask::index::{self, SigningKey};
use xtask::package;

const TARGET: &str = "x86_64-unknown-linux-gnu";

/// A fake runtime executable for `version`.
fn fake_runtime(dir: &Path, version: &str) -> std::path::PathBuf {
    let path = dir.join(format!("rune-rt-{version}"));
    std::fs::write(&path, format!("runtime {version}")).unwrap();
    path
}

/// Packages `version` for `targets` into a fresh fragments directory.
fn package(work: &Path, version: &str, targets: &[&str]) -> std::path::PathBuf {
    let fragments = work.join(format!("fragments-{version}"));
    let exe = fake_runtime(work, version);
    for target in targets {
        package::package_runtime(&version.parse().unwrap(), target, &exe, &fragments).unwrap();
    }
    fragments
}

/// Publishes the fragments in `fragments` to the mirror directory `mirror`.
fn publish(fragments: &Path, mirror: &Path, key: &SigningKey, new: bool) -> xtask::Result<()> {
    let mut idx = if new {
        index::empty_index()
    } else {
        index::current_index(mirror, key)?
    };
    let packaged = index::read_fragments(fragments)?;
    let entries: Vec<_> = packaged.iter().map(|(f, _)| f.clone()).collect();
    index::add_version(&mut idx, &entries)?;
    index::sign_archives(&packaged, key)?;
    index::copy_archives(&packaged, mirror)?;
    index::write_signed(&idx, key, mirror)?;
    Ok(())
}

fn key(work: &Path) -> SigningKey {
    let generated = index::keygen(&work.join("keys"), None).unwrap();
    SigningKey::load_with(&generated.secret_path, None).unwrap()
}

/// The mirror directory as a front reads it, over `file://`.
fn dist(mirror: &Path, key: &SigningKey) -> Dist {
    let url = url::Url::from_directory_path(mirror).unwrap();
    Dist::new(Server::Mirror(url.to_string()), &[key.public_base64()]).unwrap()
}

#[test]
fn archives_are_reproducible() {
    let work = tempfile::tempdir().unwrap();
    let exe = fake_runtime(work.path(), "0.3.1");
    let version = Version::new(0, 3, 1);
    let a = package::package_runtime(&version, TARGET, &exe, &work.path().join("a")).unwrap();
    let b = package::package_runtime(&version, TARGET, &exe, &work.path().join("b")).unwrap();
    assert_eq!(
        std::fs::read(&a.archive_path).unwrap(),
        std::fs::read(&b.archive_path).unwrap()
    );
    assert_eq!(a.fragment, b.fragment);
    assert_eq!(
        a.fragment.archive.file,
        "rune-runtime-0.3.1-x86_64-unknown-linux-gnu.tar.gz"
    );
}

#[test]
fn published_runtimes_install() {
    let work = tempfile::tempdir().unwrap();
    let mirror = work.path().join("mirror");
    let key = key(work.path());

    publish(
        &package(work.path(), "0.3.1", &[TARGET, "x86_64-pc-windows-msvc"]),
        &mirror,
        &key,
        true,
    )
    .unwrap();
    // The next release adds to the published index.
    publish(
        &package(work.path(), "0.3.2", &[TARGET]),
        &mirror,
        &key,
        false,
    )
    .unwrap();

    let dist = dist(&mirror, &key);
    let index = dist.index().unwrap();
    let versions: Vec<_> = index
        .versions
        .iter()
        .map(|v| v.version.to_string())
        .collect();
    assert_eq!(versions, ["0.3.1", "0.3.2"]);
    assert_eq!(index.versions[0].targets.len(), 2);

    let (version, archive) = index
        .select(&VersionReq::parse("0.3").unwrap(), TARGET)
        .unwrap();
    assert_eq!(version.version, Version::new(0, 3, 2));
    let home = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(home.path().join("toolchains"));
    let installed = toolchains
        .install(&dist, version, archive)
        .unwrap()
        .toolchain;
    assert_eq!(installed.version, Version::new(0, 3, 2));
    assert_eq!(installed.executable.file_name().unwrap(), "rune-rt");
    assert_eq!(
        std::fs::read_to_string(&installed.executable).unwrap(),
        "runtime 0.3.2"
    );

    // Windows archives hold rune-rt.exe.
    let (version, archive) = index
        .select(
            &VersionReq::parse("=0.3.1").unwrap(),
            "x86_64-pc-windows-msvc",
        )
        .unwrap();
    let installed = toolchains
        .install(&dist, version, archive)
        .unwrap()
        .toolchain;
    assert_eq!(installed.executable.file_name().unwrap(), "rune-rt.exe");
}

#[test]
fn published_versions_are_never_replaced() {
    let work = tempfile::tempdir().unwrap();
    let mirror = work.path().join("mirror");
    let key = key(work.path());
    let fragments = package(work.path(), "0.3.1", &[TARGET]);
    publish(&fragments, &mirror, &key, true).unwrap();

    let error = publish(&fragments, &mirror, &key, false).unwrap_err();
    assert!(error.to_string().contains("already published"), "{error}");
}

#[test]
fn yanked_versions_are_kept_but_not_picked() {
    let work = tempfile::tempdir().unwrap();
    let mirror = work.path().join("mirror");
    let key = key(work.path());
    publish(
        &package(work.path(), "0.3.1", &[TARGET]),
        &mirror,
        &key,
        true,
    )
    .unwrap();
    publish(
        &package(work.path(), "0.3.2", &[TARGET]),
        &mirror,
        &key,
        false,
    )
    .unwrap();

    let mut idx = index::current_index(&mirror, &key).unwrap();
    index::set_yanked(&mut idx, &Version::new(0, 3, 2), true).unwrap();
    index::write_signed(&idx, &key, &mirror).unwrap();

    let index = dist(&mirror, &key).index().unwrap();
    let picked = |requirement: &str| {
        index
            .select(&VersionReq::parse(requirement).unwrap(), TARGET)
            .map(|(v, _)| v.version.to_string())
    };
    assert_eq!(picked("0.3").as_deref(), Some("0.3.1"));
    assert_eq!(picked("=0.3.2").as_deref(), Some("0.3.2"));
    assert!(index::set_yanked(&mut idx, &Version::new(9, 0, 0), true).is_err());
}

#[test]
fn refuses_inconsistent_releases() {
    let work = tempfile::tempdir().unwrap();
    let mut idx = index::empty_index();

    // Two versions in one release.
    let a = package(work.path(), "0.3.1", &[TARGET]);
    let b = package(work.path(), "0.3.2", &[TARGET]);
    let mut fragments: Vec<_> = index::read_fragments(&a)
        .unwrap()
        .into_iter()
        .map(|(f, _)| f)
        .collect();
    fragments.extend(
        index::read_fragments(&b)
            .unwrap()
            .into_iter()
            .map(|(f, _)| f),
    );
    assert!(index::add_version(&mut idx, &fragments).is_err());

    // Nothing to publish.
    assert!(index::add_version(&mut idx, &[]).is_err());

    // An archive changed after it was packaged.
    let archive = a.join(format!("rune-runtime-0.3.1-{TARGET}.tar.gz"));
    let mut data = std::fs::read(&archive).unwrap();
    data.push(0);
    std::fs::write(&archive, data).unwrap();
    assert!(index::read_fragments(&a).is_err());
}

#[test]
fn the_current_index_must_be_trusted() {
    let work = tempfile::tempdir().unwrap();
    let mirror = work.path().join("mirror");
    let key = key(work.path());
    publish(
        &package(work.path(), "0.3.1", &[TARGET]),
        &mirror,
        &key,
        true,
    )
    .unwrap();

    // Another key cannot add to an index it does not trust.
    let other_dir = work.path().join("other");
    let other =
        SigningKey::load_with(&index::keygen(&other_dir, None).unwrap().secret_path, None).unwrap();
    let error = publish(
        &package(work.path(), "0.3.2", &[TARGET]),
        &mirror,
        &other,
        false,
    )
    .unwrap_err();
    assert!(error.to_string().contains("signature"), "{error}");
}

#[test]
fn keys_round_trip_encrypted() {
    let work = tempfile::tempdir().unwrap();
    let generated = index::keygen(work.path(), Some("hunter2".into())).unwrap();
    let key = SigningKey::load_with(&generated.secret_path, Some("hunter2".into())).unwrap();
    assert_eq!(key.public_base64(), generated.public_base64);
    // Not without its password, nor with another.
    assert!(SigningKey::load_with(&generated.secret_path, None).is_err());
    assert!(SigningKey::load_with(&generated.secret_path, Some("wrong".into())).is_err());
    // keygen does not replace keys.
    assert!(index::keygen(work.path(), None).is_err());
    assert_eq!(
        std::fs::read_to_string(&generated.public_path)
            .unwrap()
            .trim(),
        generated.public_base64
    );
}

#[test]
fn only_official_keys_are_official() {
    let work = tempfile::tempdir().unwrap();
    let mut key = key(work.path());
    let error = key.require_official().unwrap_err().to_string();
    assert!(error.contains(&key.public_base64()), "{error}");
    // Their secret halves are not here: only the public one is compared.
    for official in rune_toolchain::OFFICIAL_KEYS {
        key.public = minisign::PublicKey::from_base64(official).unwrap();
        key.require_official().unwrap();
    }
}

#[test]
fn signed_archives_install_without_the_index() {
    let work = tempfile::tempdir().unwrap();
    let key = key(work.path());
    let host = rune_toolchain::TARGET;
    let fragments = package(work.path(), "0.3.1", &[host, "other-target"]);
    let packaged = index::read_fragments(&fragments).unwrap();
    index::sign_archives(&packaged, &key).unwrap();
    let file = |target: &str| package::archive_file_name(&Version::new(0, 3, 1), target);
    let read = |name: String| std::fs::read(fragments.join(name)).unwrap();
    let archive = read(file(host));
    let signature = read(format!("{}.minisig", file(host)));

    let toolchains = Toolchains::new(work.path().join("toolchains"));
    let keys = TrustedKeys::new(&[key.public_base64()]).unwrap();
    let install = |data: &[u8], signature: &[u8]| {
        toolchains.install_signed(&keys, data, "archive", signature, "signature")
    };

    // Not signed by a trusted key.
    let other = SigningKey::load_with(
        &index::keygen(&work.path().join("other-keys"), None)
            .unwrap()
            .secret_path,
        None,
    )
    .unwrap();
    let foreign = other
        .sign_archive(&archive, &Version::new(0, 3, 1), host)
        .unwrap();
    assert!(matches!(
        install(&archive, foreign.as_bytes()),
        Err(Error::Signature { .. })
    ));
    // Changed after signing.
    let mut changed = archive.clone();
    *changed.last_mut().unwrap() ^= 1;
    assert!(matches!(
        install(&changed, &signature),
        Err(Error::Signature { .. })
    ));
    // Signed for another target.
    let elsewhere = read(file("other-target"));
    let elsewhere_signature = read(format!("{}.minisig", file("other-target")));
    assert!(matches!(
        install(&elsewhere, &elsewhere_signature),
        Err(Error::Archive { .. })
    ));
    // Signed as another version than its toolchain.toml says.
    let mislabeled = key
        .sign_archive(&archive, &Version::new(0, 3, 2), host)
        .unwrap();
    assert!(install(&archive, mislabeled.as_bytes()).is_err());
    assert!(toolchains.list().unwrap().is_empty());

    let installed = install(&archive, &signature).unwrap();
    assert!(!installed.already_installed);
    assert_eq!(installed.toolchain.version, Version::new(0, 3, 1));
    assert!(install(&archive, &signature).unwrap().already_installed);
}
