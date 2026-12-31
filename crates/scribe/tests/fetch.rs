//! Installing mods from stand-in registries, and what `rune.lock` pins.

use rmod::{Checksum, Limits, Package};
use rmod_api::{IndexVersion, ModIndex};
use rune_manifest::{Lockfile, Manifest, Source};
use scribe::{Error, Installed, ModOrigin, ModSource, ModStore, install, resolve};
use semver::Version;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::Path;

const URL: &str = "https://mods.example.com";
const OTHER_URL: &str = "https://other.example.com";

/// A registry in memory, which records the downloads it serves.
struct FakeRegistry {
    url: &'static str,
    mods: BTreeMap<String, Vec<(IndexVersion, Vec<u8>)>>,
    downloads: RefCell<Vec<String>>,
}

impl FakeRegistry {
    fn new(url: &'static str) -> Self {
        Self {
            url,
            mods: BTreeMap::new(),
            downloads: RefCell::default(),
        }
    }

    fn publish(&mut self, name: &str, version: &str, yanked: bool) {
        self.publish_archive(name, version, yanked, archive(name, version, b""));
    }

    fn publish_archive(&mut self, name: &str, version: &str, yanked: bool, archive: Vec<u8>) {
        let package = Package::from_archive(&archive, Limits::default()).unwrap();
        let entry = IndexVersion {
            version: version.parse().unwrap(),
            dependencies: package.manifest().dependencies.clone(),
            compat: package.manifest().compat.clone(),
            checksum: Checksum::of(&archive),
            content_hash: package.content_hash(),
            yanked,
        };
        self.mods
            .entry(name.to_owned())
            .or_default()
            .push((entry, archive));
    }

    /// Publishes `name` at `version` declaring `compat.rune = compat`.
    fn publish_compat(&mut self, name: &str, version: &str, compat: &str) {
        let manifest = format!(
            "[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"{name}.wasm\"\n\n\
             [compat]\nrune = \"{compat}\"\n"
        );
        let package = Package::new(manifest, b"\0asm".to_vec()).unwrap();
        self.publish_archive(name, version, false, package.to_archive());
    }

    /// Publishes `name` at `version` with `dependencies`, as written in `rmod.toml`.
    fn publish_with(&mut self, name: &str, version: &str, dependencies: &str) {
        let archive = archive_with(name, version, dependencies);
        self.publish_archive(name, version, false, archive);
    }

    fn set_yanked(&mut self, name: &str, yanked: bool) {
        for (entry, _) in self.mods.get_mut(name).unwrap() {
            entry.yanked = yanked;
        }
    }
}

impl ModSource for FakeRegistry {
    fn url(&self) -> &str {
        self.url
    }

    fn index(&self, name: &str) -> Result<Option<ModIndex>, String> {
        Ok(self.mods.get(name).map(|versions| ModIndex {
            name: name.to_owned(),
            versions: versions.iter().map(|(entry, _)| entry.clone()).collect(),
        }))
    }

    fn download(
        &self,
        name: &str,
        version: &Version,
        _checksum: &Checksum,
    ) -> Result<Vec<u8>, String> {
        self.downloads
            .borrow_mut()
            .push(format!("{name} {version}"));
        let (_, archive) = self.mods[name]
            .iter()
            .find(|(entry, _)| entry.version == *version)
            .ok_or("no such version")?;
        Ok(archive.clone())
    }
}

/// An archive of `name` at `version`, whose entry ends with `extra`.
fn archive(name: &str, version: &str, extra: &[u8]) -> Vec<u8> {
    let manifest =
        format!("[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"mod.wasm\"\n");
    let entry = [b"\0asm".as_slice(), extra].concat();
    Package::new(manifest, entry).unwrap().to_archive()
}

fn archive_with(name: &str, version: &str, dependencies: &str) -> Vec<u8> {
    let manifest = format!(
        "[mod]\nname = \"{name}\"\nversion = \"{version}\"\nentry = \"mod.wasm\"\n\n\
         [dependencies]\n{dependencies}"
    );
    Package::new(manifest, b"\0asm".to_vec())
        .unwrap()
        .to_archive()
}

/// `archive` compressed again at another level: the same files in other bytes.
fn recompressed(archive: &[u8]) -> Vec<u8> {
    let mut tar = Vec::new();
    flate2::read::GzDecoder::new(archive)
        .read_to_end(&mut tar)
        .unwrap();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    gzip.write_all(&tar).unwrap();
    let other = gzip.finish().unwrap();
    assert_ne!(other, archive);
    other
}

/// A project requiring Rune `rune` with `mods`.
fn project_on(rune: &str, mods: &str) -> Manifest {
    format!("[project]\nname = \"game\"\nversion = \"0.1.0\"\n\n[compat]\nrune = \"{rune}\"\n\n[mods]\n{mods}")
        .parse()
        .unwrap()
}

fn project(mods: &str) -> Manifest {
    format!("[project]\nname = \"game\"\nversion = \"0.1.0\"\n\n[mods]\n{mods}")
        .parse()
        .unwrap()
}

/// Installs from the registries in `registries`, `registry` being the one given.
fn run(
    manifest: &Manifest,
    lock: Option<&Lockfile>,
    store: &ModStore,
    registry: Option<&str>,
    registries: &[&FakeRegistry],
) -> Result<Installed, Error> {
    install(manifest, Path::new("."), lock, store, registry, |url| {
        *registries
            .iter()
            .find(|r| r.url == url)
            .unwrap_or_else(|| panic!("no registry at {url}"))
    })
}

fn unresolved(err: Error) -> Vec<(String, String)> {
    match err {
        Error::Unresolved(mods) => mods.into_iter().map(|m| (m.name, m.reason)).collect(),
        other => panic!("expected unresolved mods, got {other}"),
    }
}

fn versions(lock: &Lockfile) -> Vec<String> {
    lock.mods()
        .iter()
        .map(|m| format!("{} {}", m.name, m.version))
        .collect()
}

#[test]
fn mods_in_scopes_are_installed_and_locked_by_their_own_names() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut registry = FakeRegistry::new(URL);
    registry.publish("@alice/physics", "1.2.0", false);
    registry.publish("@bob/physics", "2.0.0", false);
    let manifest = project("physics = \"@alice/physics@1\"\nphysics2 = \"@bob/physics@2\"\n");
    let lockfile = run(&manifest, None, &store, Some(URL), &[&registry])
        .unwrap()
        .lockfile;
    assert_eq!(
        versions(&lockfile),
        ["@alice/physics 1.2.0", "@bob/physics 2.0.0"]
    );

    // Another alias is not another mod: it stays locked.
    registry.publish("@alice/physics", "1.3.0", false);
    let manifest = project("world = \"@alice/physics@1\"\n");
    let again = run(&manifest, Some(&lockfile), &store, Some(URL), &[&registry]).unwrap();
    assert_eq!(versions(&again.lockfile), ["@alice/physics 1.2.0"]);
    assert!(again.downloaded.is_empty());
}

#[test]
fn bare_names_are_only_looked_for_in_the_store() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    // No registry is asked: `run` would panic.
    let install = || run(&project("ui = \"1\""), None, &store, Some(URL), &[]);
    let problems = unresolved(install().unwrap_err());
    assert!(problems[0].1.contains("@scope/ui@^1"), "{problems:?}");

    let ui = Package::from_archive(&archive("ui", "1.0.0", b""), Limits::default()).unwrap();
    store.add_package(&ui, Source::Local, false).unwrap();
    assert_eq!(versions(&install().unwrap().lockfile), ["ui 1.0.0"]);
}

#[test]
fn downloads_newest_matching_versions_and_locks_them() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut registry = FakeRegistry::new(URL);
    registry.publish("@alice/physics", "1.0.0", false);
    registry.publish("@alice/physics", "1.2.0", false);
    registry.publish("@alice/physics", "1.3.0", true);
    registry.publish("@alice/physics", "2.0.0", false);
    registry.publish("@alice/ui", "0.3.1", false);
    let manifest = project("physics = \"@alice/physics@1\"\nui = \"@alice/ui@0.3\"\n");

    let installed = run(&manifest, None, &store, Some(URL), &[&registry]).unwrap();
    assert_eq!(
        versions(&installed.lockfile),
        ["@alice/physics 1.2.0", "@alice/ui 0.3.1"]
    );
    assert_eq!(installed.downloaded.len(), 2);
    let physics = installed.lockfile.get("@alice/physics").unwrap();
    assert_eq!(physics.source, Source::registry(URL));
    assert_eq!(
        physics.content_hash,
        registry.mods["@alice/physics"][1].0.content_hash
    );

    let mods = resolve(&manifest, Path::new("."), &store, Some(&installed.lockfile)).unwrap();
    assert!(
        mods.iter()
            .all(|m| m.origin == ModOrigin::Store && m.entry.is_file())
    );

    // Everything is stored now: installing again downloads nothing and locks the same.
    let again = run(
        &manifest,
        Some(&installed.lockfile),
        &store,
        Some(URL),
        &[&registry],
    )
    .unwrap();
    assert!(again.downloaded.is_empty());
    assert_eq!(again.lockfile, installed.lockfile);
    assert_eq!(registry.downloads.borrow().len(), 2);
}

#[test]
fn locked_versions_are_kept_and_fetched_from_their_registry() {
    let tmp = tempfile::tempdir().unwrap();
    let mut registry = FakeRegistry::new(URL);
    registry.publish("@alice/ui", "1.0.0", false);
    let manifest = project("ui = \"@alice/ui@1\"\n");
    let lock = run(
        &manifest,
        None,
        &ModStore::new(tmp.path().join("a")),
        Some(URL),
        &[&registry],
    )
    .unwrap()
    .lockfile;

    // A newer version and a yank do not move the lock; on an empty store, the locked
    // version comes from the registry the lock names, without `--registry`.
    registry.publish("@alice/ui", "1.1.0", false);
    registry.set_yanked("@alice/ui", true);
    let store = ModStore::new(tmp.path().join("b"));
    let installed = run(&manifest, Some(&lock), &store, None, &[&registry]).unwrap();
    assert_eq!(installed.lockfile, lock);
    assert_eq!(versions(&installed.downloaded_lock()), ["@alice/ui 1.0.0"]);

    // Without a lock entry matching rune.toml, a new version is picked.
    registry.set_yanked("@alice/ui", false);
    let installed = run(
        &project("ui = \"@alice/ui@1.1\"\n"),
        Some(&lock),
        &store,
        Some(URL),
        &[&registry],
    )
    .unwrap();
    assert_eq!(versions(&installed.lockfile), ["@alice/ui 1.1.0"]);
}

#[test]
fn same_version_from_two_registries_is_kept_apart() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut first = FakeRegistry::new(URL);
    first.publish("@alice/ui", "1.0.0", false);
    let mut second = FakeRegistry::new(OTHER_URL);
    second.publish_archive(
        "@alice/ui",
        "1.0.0",
        false,
        archive("@alice/ui", "1.0.0", b"other"),
    );
    let manifest = project("ui = \"@alice/ui@1\"\n");
    let both = [&first, &second];

    let from_first = run(&manifest, None, &store, Some(URL), &both)
        .unwrap()
        .lockfile;
    // The store's copy from the first registry is not used for the second: it is another
    // mod that happens to share the name and version.
    let from_second = run(&manifest, None, &store, Some(OTHER_URL), &both)
        .unwrap()
        .lockfile;
    let (a, b) = (
        from_first.get("@alice/ui").unwrap(),
        from_second.get("@alice/ui").unwrap(),
    );
    assert_eq!(b.source, Source::registry(OTHER_URL));
    assert_ne!(a.content_hash, b.content_hash);
    assert_eq!(store.list().unwrap().len(), 2);

    // Each lockfile resolves to its own copy.
    let dir = |lock| {
        resolve(&manifest, Path::new("."), &store, Some(lock)).unwrap()[0]
            .dir
            .clone()
    };
    assert_ne!(dir(&from_first), dir(&from_second));
}

#[test]
fn reports_what_cannot_be_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut registry = FakeRegistry::new(URL);
    registry.publish("@alice/ui", "1.0.0", false);
    registry.publish("@alice/old", "1.0.0", true);
    // An archive that does not hold what the index says.
    registry.publish_archive(
        "@alice/liar",
        "1.0.0",
        false,
        archive("@alice/other", "1.0.0", b""),
    );
    let manifest = project(
        "ui = \"@alice/ui@1\"\nmissing = \"@alice/missing@1\"\nold = \"@alice/old@1\"\nliar = \"@alice/liar@1\"\n",
    );

    let mut problems =
        unresolved(run(&manifest, None, &store, Some(URL), &[&registry]).unwrap_err());
    problems.sort();
    let names: Vec<_> = problems.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["liar", "missing", "old"]);
    assert!(
        problems[0].1.contains("holds @alice/other 1.0.0"),
        "{problems:?}"
    );
    assert!(problems[1].1.contains("not found"), "{problems:?}");
    assert!(problems[2].1.contains("available: none"), "{problems:?}");
    // What could be installed was stored anyway.
    assert!(
        store
            .find("@alice/ui", &"1".parse().unwrap(), None)
            .unwrap()
            .is_some()
    );

    // Offline, a missing mod cannot be installed.
    let problems = unresolved(
        run(
            &project("other = \"@alice/other@1\""),
            None,
            &store,
            None,
            &[],
        )
        .unwrap_err(),
    );
    assert!(problems[0].1.contains("stored: none"), "{problems:?}");
}

#[test]
fn rejects_archives_that_do_not_match() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut registry = FakeRegistry::new(URL);
    registry.publish("@alice/ui", "1.0.0", false);
    let manifest = project("ui = \"@alice/ui@1\"");
    let lock = run(
        &manifest,
        None,
        &ModStore::new(tmp.path().join("a")),
        Some(URL),
        &[&registry],
    )
    .unwrap()
    .lockfile;

    // The registry serves another archive than the one its index lists.
    registry.mods.get_mut("@alice/ui").unwrap()[0].1 = archive("@alice/ui", "1.0.0", b"other");
    let problems = unresolved(run(&manifest, None, &store, Some(URL), &[&registry]).unwrap_err());
    assert!(problems[0].1.contains("checksum"), "{problems:?}");

    // The archive matches the index, but its files do not.
    registry.mods.get_mut("@alice/ui").unwrap()[0].0.checksum = Checksum::of(&other_archive());
    let problems = unresolved(run(&manifest, None, &store, Some(URL), &[&registry]).unwrap_err());
    assert!(
        problems[0].1.contains("content hash the index lists"),
        "{problems:?}"
    );

    // The registry now lists other files than the ones locked.
    registry.mods.get_mut("@alice/ui").unwrap().clear();
    registry.publish_archive("@alice/ui", "1.0.0", false, other_archive());
    let problems =
        unresolved(run(&manifest, Some(&lock), &store, Some(URL), &[&registry]).unwrap_err());
    assert!(
        problems[0].1.contains("another content hash"),
        "{problems:?}"
    );
    assert!(store.list().unwrap().is_empty());
}

fn other_archive() -> Vec<u8> {
    archive("@alice/ui", "1.0.0", b"other")
}

#[test]
fn locks_hold_when_the_archive_is_built_again() {
    let tmp = tempfile::tempdir().unwrap();
    let mut registry = FakeRegistry::new(URL);
    registry.publish("@alice/ui", "1.0.0", false);
    let manifest = project("ui = \"@alice/ui@1\"");
    let lock = run(
        &manifest,
        None,
        &ModStore::new(tmp.path().join("a")),
        Some(URL),
        &[&registry],
    )
    .unwrap()
    .lockfile;

    // The registry serves the same files compressed otherwise, as after a change of
    // compressor: the archive checksum changes, but not the mod.
    let archive = recompressed(&registry.mods["@alice/ui"][0].1);
    registry.mods.get_mut("@alice/ui").unwrap().clear();
    registry.publish_archive("@alice/ui", "1.0.0", false, archive);
    let store = ModStore::new(tmp.path().join("b"));
    let installed = run(&manifest, Some(&lock), &store, None, &[&registry]).unwrap();
    assert_eq!(installed.lockfile, lock);
    assert_eq!(versions(&installed.downloaded_lock()), ["@alice/ui 1.0.0"]);
}

#[test]
fn same_files_from_two_registries_are_stored_once() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut first = FakeRegistry::new(URL);
    first.publish("@alice/ui", "1.0.0", false);
    let mut mirror = FakeRegistry::new(OTHER_URL);
    mirror.publish_archive(
        "@alice/ui",
        "1.0.0",
        false,
        recompressed(&first.mods["@alice/ui"][0].1),
    );
    let manifest = project("ui = \"@alice/ui@1\"\n");
    let both = [&first, &mirror];

    let from_first = run(&manifest, None, &store, Some(URL), &both)
        .unwrap()
        .lockfile;
    // The mirror lists the same content hash: the stored copy is used, without a download,
    // and locked to the mirror.
    let from_mirror = run(&manifest, None, &store, Some(OTHER_URL), &both).unwrap();
    assert!(from_mirror.downloaded.is_empty());
    assert!(mirror.downloads.borrow().is_empty());
    let (a, b) = (
        from_first.get("@alice/ui").unwrap(),
        from_mirror.lockfile.get("@alice/ui").unwrap(),
    );
    assert_eq!(a.content_hash, b.content_hash);
    assert_eq!(b.source, Source::registry(OTHER_URL));
    assert_eq!(store.list().unwrap().len(), 1);

    // Either lockfile resolves to the one stored copy.
    let resolved = resolve(
        &manifest,
        Path::new("."),
        &store,
        Some(&from_mirror.lockfile),
    );
    assert_eq!(resolved.unwrap()[0].dir, store.list().unwrap()[0].dir);
}

trait DownloadedLock {
    fn downloaded_lock(&self) -> Lockfile;
}

impl DownloadedLock for Installed {
    /// The downloaded mods, as a lockfile to compare.
    fn downloaded_lock(&self) -> Lockfile {
        Lockfile::new(self.downloaded.iter().map(|m| m.locked())).unwrap()
    }
}

#[test]
fn picks_versions_that_work_with_the_project_rune_requirement() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut registry = FakeRegistry::new(URL);
    registry.publish_compat("@alice/ui", "1.0.0", "0.2");
    registry.publish_compat("@alice/ui", "1.1.0", ">=0.2, <0.4");
    registry.publish_compat("@alice/ui", "1.2.0", "0.4");
    registry.publish("@alice/plain", "1.0.0", false);
    let mods = "ui = \"@alice/ui@1\"\nplain = \"@alice/plain@1\"\n";

    let on_04 = run(
        &project_on("0.4", mods),
        None,
        &store,
        Some(URL),
        &[&registry],
    )
    .unwrap();
    assert_eq!(
        versions(&on_04.lockfile),
        ["@alice/plain 1.0.0", "@alice/ui 1.2.0"]
    );

    // The project moves back to 0.3: the locked 1.2.0 no longer works with it, and the
    // newest that does is picked again, from the registry.
    let on_03 = project_on("0.3", mods);
    let installed = run(
        &on_03,
        Some(&on_04.lockfile),
        &store,
        Some(URL),
        &[&registry],
    )
    .unwrap();
    assert_eq!(
        versions(&installed.lockfile),
        ["@alice/plain 1.0.0", "@alice/ui 1.1.0"]
    );
    // Without a registry, the store holds 1.1.0 and 1.2.0: the same is picked.
    let offline = run(&on_03, None, &store, None, &[]).unwrap();
    assert_eq!(offline.lockfile, installed.lockfile);
    // Resolving without a lock prefers the same.
    let resolved = resolve(&on_03, Path::new("."), &store, None).unwrap();
    let ui = resolved.iter().find(|m| m.name == "@alice/ui").unwrap();
    assert_eq!(ui.version, Version::new(1, 1, 0));

    // No version works with 0.5, nor with a project that accepts any Rune version.
    for manifest in [project_on("0.5", mods), project(mods)] {
        let reasons =
            unresolved(run(&manifest, None, &store, Some(URL), &[&registry]).unwrap_err());
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        assert_eq!(reasons[0].0, "ui");
        assert!(
            reasons[0].1.contains("1.2.0 works with Rune ^0.4"),
            "{}",
            reasons[0].1
        );
        let offline = unresolved(run(&manifest, None, &store, None, &[]).unwrap_err());
        assert!(offline[0].1.contains("works with Rune"), "{}", offline[0].1);
    }
}

#[test]
fn what_mods_depend_on_is_installed_too() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut registry = FakeRegistry::new(URL);
    registry.publish_with("@alice/enemies", "1.0.0", "paths = \"@bob/paths@1\"\n");
    registry.publish_with("@bob/paths", "1.1.0", "grid = \"@bob/grid@0.2\"\n");
    registry.publish("@bob/paths", "2.0.0", false);
    registry.publish("@bob/grid", "0.2.0", false);
    let manifest = project("enemies = \"@alice/enemies@1\"\n");
    let installed = run(&manifest, None, &store, Some(URL), &[&registry]).unwrap();
    let expected = [
        "@alice/enemies 1.0.0",
        "@bob/grid 0.2.0",
        "@bob/paths 1.1.0",
    ];
    assert_eq!(versions(&installed.lockfile), expected);
    assert_eq!(installed.downloaded.len(), 3);

    // They are locked as those of the project are, and come from where they are locked.
    registry.publish("@bob/grid", "0.2.1", false);
    let empty = ModStore::new(tmp.path().join("other"));
    for store in [&store, &empty] {
        let again = run(
            &manifest,
            Some(&installed.lockfile),
            store,
            None,
            &[&registry],
        )
        .unwrap();
        assert_eq!(again.lockfile, installed.lockfile);
    }
    let resolved = resolve(&manifest, Path::new("."), &empty, Some(&installed.lockfile)).unwrap();
    let shown: Vec<_> = resolved
        .iter()
        .map(|m| (m.alias.as_deref(), m.name.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            (Some("enemies"), "@alice/enemies"),
            (None, "@bob/grid"),
            (None, "@bob/paths"),
        ]
    );

    // One that nothing needs any more is not locked any more.
    registry.publish("@alice/enemies", "2.0.0", false);
    let manifest = project("enemies = \"@alice/enemies@2\"\n");
    let lock = Some(&installed.lockfile);
    let installed = run(&manifest, lock, &store, Some(URL), &[&registry]).unwrap();
    assert_eq!(versions(&installed.lockfile), ["@alice/enemies 2.0.0"]);
}

#[test]
fn versions_are_picked_that_fit_together() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut registry = FakeRegistry::new(URL);
    registry.publish_with("@alice/a", "1.0.0", "shared = \"@bob/shared@1\"\n");
    registry.publish_with("@alice/a", "1.1.0", "shared = \"@bob/shared@2\"\n");
    registry.publish_with("@alice/b", "1.0.0", "shared = \"@bob/shared@>=1, <1.5\"\n");
    registry.publish_with("@alice/c", "1.0.0", "gone = \"@bob/gone@1\"\n");
    for version in ["1.4.0", "1.5.0", "2.0.0"] {
        registry.publish("@bob/shared", version, false);
    }
    let install = |mods: &str, lock: Option<&Lockfile>| {
        run(&project(mods), lock, &store, Some(URL), &[&registry])
    };
    let a = "a = \"@alice/a@1\"\n";
    let alone = install(a, None).unwrap().lockfile;
    assert_eq!(versions(&alone), ["@alice/a 1.1.0", "@bob/shared 2.0.0"]);
    // What is locked moves if it has to, for a mod that was added.
    let both = install("a = \"@alice/a@1\"\nb = \"@alice/b@1\"\n", Some(&alone));
    assert_eq!(
        versions(&both.unwrap().lockfile),
        ["@alice/a 1.0.0", "@alice/b 1.0.0", "@bob/shared 1.4.0"]
    );

    let downloads = registry.downloads.borrow().len();
    let error = |mods: &str| unresolved(install(mods, None).unwrap_err());
    let problems = error("a = \"@alice/a@1.1\"\nb = \"@alice/b@1\"\n");
    assert_eq!(problems[0].0, "@bob/shared");
    for by in ["`^2` by `@alice/a` 1.1.0", "by `@alice/b` 1.0.0"] {
        assert!(problems[0].1.contains(by), "{problems:?}");
    }
    let problems = error("c = \"@alice/c@1\"\n");
    assert_eq!(problems[0].0, "@bob/gone");
    assert!(
        problems[0]
            .1
            .contains("required by `@alice/c` 1.0.0: not found"),
        "{problems:?}"
    );
    // Nothing is downloaded for what cannot run.
    assert_eq!(registry.downloads.borrow().len(), downloads);
}

#[test]
fn an_index_has_to_list_the_dependencies_of_the_archive() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ModStore::new(tmp.path().join("store"));
    let mut registry = FakeRegistry::new(URL);
    registry.publish_with("@alice/a", "1.0.0", "b = \"@alice/b@1\"\n");
    let (entry, _) = &mut registry.mods.get_mut("@alice/a").unwrap()[0];
    entry.dependencies.clear();
    let manifest = project("a = \"@alice/a@1\"\n");
    let problems = unresolved(run(&manifest, None, &store, Some(URL), &[&registry]).unwrap_err());
    assert!(
        problems[0].1.contains("dependencies the index lists"),
        "{problems:?}"
    );
    assert!(store.list().unwrap().is_empty());
}
