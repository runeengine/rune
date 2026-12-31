//! Installing the mods a project needs: picking versions, downloading those missing from
//! the store and writing them down in `rune.lock`.

use crate::compat::{compat_fits, describe_compat, describe_need};
use crate::resolve::scope_hint;
use crate::{Error, ModStore, StoredMod, Unresolved};
use rmod::{Checksum, Compat, Limits, Package};
use rmod_api::{IndexVersion, ModIndex};
use rune_manifest::{LockedMod, Lockfile, Manifest, Source};
use semver::{Version, VersionReq};

/// A registry mods are downloaded from, or a stand-in in tests.
pub trait ModSource {
    /// Base URL of the registry, as recorded in `rune.lock`.
    fn url(&self) -> &str;

    /// Every version of `name`, or `None` if the registry has no such mod.
    fn index(&self, name: &str) -> Result<Option<ModIndex>, String>;

    /// The archive of `name` at `version`, which must have `checksum`.
    fn download(
        &self,
        name: &str,
        version: &Version,
        checksum: &Checksum,
    ) -> Result<Vec<u8>, String>;
}

impl ModSource for rmod_client::Client {
    fn url(&self) -> &str {
        self.base_url()
    }

    fn index(&self, name: &str) -> Result<Option<ModIndex>, String> {
        rmod_client::Client::index(self, name).map_err(|e| e.to_string())
    }

    fn download(
        &self,
        name: &str,
        version: &Version,
        checksum: &Checksum,
    ) -> Result<Vec<u8>, String> {
        rmod_client::Client::download(self, name, version, checksum).map_err(|e| e.to_string())
    }
}

impl<T: ModSource + ?Sized> ModSource for &T {
    fn url(&self) -> &str {
        (**self).url()
    }

    fn index(&self, name: &str) -> Result<Option<ModIndex>, String> {
        (**self).index(name)
    }

    fn download(
        &self,
        name: &str,
        version: &Version,
        checksum: &Checksum,
    ) -> Result<Vec<u8>, String> {
        (**self).download(name, version, checksum)
    }
}

/// The newest version in `index` that matches `requirement`, is not yanked and works with
/// every Rune version `rune` (the project's requirement) allows, per its `compat.rune` (see
/// [`fits`](crate::fits)): the one a new resolution picks.
pub fn select<'a>(
    index: &'a ModIndex,
    requirement: &VersionReq,
    rune: Option<&VersionReq>,
) -> Option<&'a IndexVersion> {
    index
        .versions
        .iter()
        .filter(|v| !v.yanked && requirement.matches(&v.version))
        .filter(|v| compat_fits(rune, &v.compat))
        .max_by(|a, b| a.version.cmp(&b.version))
}

/// What [`install`] did.
#[derive(Debug)]
pub struct Installed {
    /// The lockfile for the project's mods as installed.
    pub lockfile: Lockfile,
    /// Mods downloaded into the store.
    pub downloaded: Vec<StoredMod>,
}

/// Makes sure the store holds a mod for every dependency `manifest` declares by version,
/// and returns the lockfile that pins them.
///
/// For each dependency:
/// - If `lock` pins a version that still matches the requirement and works with the
///   project's Rune requirement, exactly that mod (same version and content hash) is used,
///   downloaded from the registry the lockfile names if it is not stored. Locked versions are
///   used even when they have been yanked since.
/// - Otherwise, the newest matching version in the store is used: with a `registry`, only
///   copies from it or local builds (`scribe store add`), the registry's first.
/// - Failing that, the newest matching version that is not yanked is taken from `registry`:
///   downloaded, unless the store already holds the same files from elsewhere.
///
/// Mods with a bare name are only looked for in the store: those in registries are in a scope.
///
/// A version "works with" the project when its `compat.rune` contains every Rune version the
/// project's own allows (see [`fits`](crate::fits)); others are never picked.
///
/// `connect` opens the registry at a URL. Every mod that could not be installed is reported
/// together in [`Error::Unresolved`], after the others are stored.
pub fn install<S: ModSource>(
    manifest: &Manifest,
    lock: Option<&Lockfile>,
    store: &ModStore,
    registry: Option<&str>,
    connect: impl Fn(&str) -> S,
) -> Result<Installed, Error> {
    let registry_source = registry.map(Source::registry);
    let rune = rune_manifest::project_versions(manifest).map_err(Error::ProjectManifest)?;
    let rune = rune.as_ref();
    let mut locked = Vec::new();
    let mut downloaded = Vec::new();
    let mut unresolved = Vec::new();
    for (alias, dependency) in &manifest.mods {
        let (Some(name), Some(requirement)) = (dependency.name(alias), dependency.version()) else {
            continue;
        };
        let pinned = lock
            .and_then(|lock| lock.get(name))
            .filter(|pinned| requirement.matches(&pinned.version));
        let registry = registry_source
            .as_ref()
            .filter(|_| !rmod::is_valid_bare_name(name));
        let new = || install_new(name, requirement, rune, store, registry, &connect);
        let result = match pinned {
            // A pinned version that no longer works with the project, whose Rune requirement
            // changed, is picked again, as one that no longer matches is.
            Some(pinned) => install_locked(pinned, rune, store, &connect)
                .and_then(|installed| installed.map_or_else(new, Ok)),
            None => new(),
        };
        match result {
            Ok((module, was_downloaded)) => {
                locked.push(module.locked());
                if was_downloaded {
                    downloaded.push(module);
                }
            }
            Err(reason) => unresolved.push(Unresolved {
                name: alias.clone(),
                reason,
            }),
        }
    }
    if !unresolved.is_empty() {
        return Err(Error::Unresolved(unresolved));
    }
    let lockfile = Lockfile::new(locked).map_err(Error::Lockfile)?;
    Ok(Installed {
        lockfile,
        downloaded,
    })
}

/// The stored mod `pinned` names, downloaded if needed. Also says whether it was downloaded.
/// `None` if it does not work with `rune`, the project's Rune requirement.
fn install_locked<S: ModSource>(
    pinned: &LockedMod,
    rune: Option<&VersionReq>,
    store: &ModStore,
    connect: &impl Fn(&str) -> S,
) -> Result<Option<(StoredMod, bool)>, String> {
    if let Some(stored) = store.find_locked(pinned).map_err(|e| e.to_string())? {
        if !compat_fits(rune, &stored.compat()) {
            return Ok(None);
        }
        // The same files, perhaps stored from elsewhere: still locked to where they were.
        let source = pinned.source.clone();
        return Ok(Some((StoredMod { source, ..stored }, false)));
    }
    let Source::Registry(url) = &pinned.source else {
        return Err(format!(
            "{} {} is locked as a local build that is not in the store; add it with \
             `scribe store add <DIR>`, or remove it from {} to pick another",
            pinned.name,
            pinned.version,
            rune_manifest::LOCK_FILE_NAME
        ));
    };
    let source = connect(url);
    let index = source
        .index(&pinned.name)?
        .ok_or_else(|| format!("not found in {url}, where it is locked from"))?;
    let entry = index
        .versions
        .iter()
        .find(|v| v.version == pinned.version)
        .ok_or_else(|| format!("locked version {} is not in {url}", pinned.version))?;
    if entry.content_hash != pinned.content_hash {
        return Err(format!(
            "{url} lists another content hash for {} than {}: the version was replaced or \
             the registry is not the one it was locked from",
            pinned.version,
            rune_manifest::LOCK_FILE_NAME
        ));
    }
    if !compat_fits(rune, &entry.compat) {
        return Ok(None);
    }
    download(&pinned.name, entry, store, &source).map(|module| Some((module, true)))
}

/// The newest stored mod matching `requirement` that may be used with `registry`, or else
/// the newest downloaded from it. Also says whether it was downloaded.
fn install_new<S: ModSource>(
    name: &str,
    requirement: &VersionReq,
    rune: Option<&VersionReq>,
    store: &ModStore,
    registry: Option<&Source>,
    connect: &impl Fn(&str) -> S,
) -> Result<(StoredMod, bool), String> {
    // With a registry, a stored copy of the same name and version from another registry is
    // another mod: only copies from that registry, or local builds, are used.
    let stored = store
        .entries(name)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|m| requirement.matches(&m.version))
        .filter(|m| registry.is_none_or(|r| m.source == *r || m.source == Source::Local))
        .filter(|m| compat_fits(rune, &m.compat()))
        .max_by_key(|m| (m.version.clone(), Some(&m.source) == registry));
    if let Some(stored) = stored {
        return Ok((stored, false));
    }
    let Some(Source::Registry(url)) = registry else {
        let stored = store.entries(name).map_err(|e| e.to_string())?;
        let unfit: Vec<_> = stored
            .iter()
            .filter(|m| requirement.matches(&m.version))
            .map(|m| (m.version.clone(), m.compat()))
            .collect();
        if !unfit.is_empty() {
            return Err(no_version_works(requirement, rune, unfit));
        }
        return Err(format!(
            "no version matching `{requirement}` in {} (stored: {}){}",
            store.root().display(),
            list_or_none(stored.into_iter().map(|m| m.version)),
            scope_hint(name, requirement)
        ));
    };
    let source = connect(url);
    let index = source
        .index(name)?
        .ok_or_else(|| format!("not found in {url}"))?;
    let entry = select(&index, requirement, rune).ok_or_else(|| {
        let unfit: Vec<_> = index
            .versions
            .iter()
            .filter(|v| !v.yanked && requirement.matches(&v.version))
            .map(|v| (v.version.clone(), v.compat.clone()))
            .collect();
        if !unfit.is_empty() {
            return no_version_works(requirement, rune, unfit);
        }
        let available = index
            .versions
            .iter()
            .filter(|v| !v.yanked)
            .map(|v| v.version.clone());
        format!(
            "no version matching `{requirement}` in {url} (available: {})",
            list_or_none(available)
        )
    })?;
    if let Some(stored) = store
        .find_exact(name, &entry.version, &entry.content_hash)
        .map_err(|e| e.to_string())?
    {
        // The same files, stored from another registry: locked to this one.
        let source = Source::registry(url);
        return Ok((StoredMod { source, ..stored }, false));
    }
    download(name, entry, store, &source).map(|module| (module, true))
}

/// Why none of the versions matching `requirement`, which work with these runtimes, can
/// be used by a project needing `rune`.
fn no_version_works(
    requirement: &VersionReq,
    rune: Option<&VersionReq>,
    unfit: Vec<(Version, Compat)>,
) -> String {
    let unfit: Vec<String> = unfit
        .into_iter()
        .map(|(version, compat)| format!("{version} {}", describe_compat(&compat)))
        .collect();
    format!(
        "no version matching `{requirement}` works with {} ({})",
        describe_need(rune),
        unfit.join(", ")
    )
}

fn list_or_none(versions: impl IntoIterator<Item = Version>) -> String {
    let versions: Vec<String> = versions.into_iter().map(|v| v.to_string()).collect();
    if versions.is_empty() {
        "none".to_owned()
    } else {
        versions.join(", ")
    }
}

/// Downloads the archive of `name` that `entry` lists, checks it against the index (its
/// checksum before unpacking it, then its content hash) and stores it.
fn download(
    name: &str,
    entry: &IndexVersion,
    store: &ModStore,
    source: &impl ModSource,
) -> Result<StoredMod, String> {
    let archive = source.download(name, &entry.version, &entry.checksum)?;
    // Checked here too, so that every source is held to the index.
    if !entry.checksum.matches(&archive) {
        return Err(format!(
            "the archive of {} does not have the checksum the index lists",
            entry.version
        ));
    }
    let package = Package::from_archive(&archive, Limits::default()).map_err(|e| e.to_string())?;
    let module = &package.manifest().module;
    if module.name != name || module.version != entry.version {
        return Err(format!(
            "the archive of {} {} holds {} {}",
            name, entry.version, module.name, module.version
        ));
    }
    if package.content_hash() != entry.content_hash {
        return Err(format!(
            "the files of {} do not have the content hash the index lists",
            entry.version
        ));
    }
    store
        .add_package(&package, Source::registry(source.url()), false)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmod::ContentHash;

    fn version(v: &str, yanked: bool) -> IndexVersion {
        IndexVersion {
            version: v.parse().unwrap(),
            dependencies: Default::default(),
            compat: Compat::default(),
            checksum: Checksum::of(v.as_bytes()),
            content_hash: ContentHash::of_files([("rmod.toml", v.as_bytes())]),
            yanked,
        }
    }

    #[test]
    fn selects_newest_matching_unyanked() {
        let index = ModIndex {
            name: "ui".into(),
            versions: vec![
                version("1.0.0", false),
                version("1.2.0", false),
                version("1.3.0", true),
                version("2.0.0", false),
            ],
        };
        let pick =
            |req: &str| select(&index, &req.parse().unwrap(), None).map(|v| v.version.to_string());
        assert_eq!(pick("1").as_deref(), Some("1.2.0"));
        assert_eq!(pick("=1.3.0"), None);
        assert_eq!(pick("*").as_deref(), Some("2.0.0"));
        assert_eq!(pick("3"), None);
    }
}
