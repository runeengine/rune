//! Installing the mods a project needs: picking versions, downloading those missing from
//! the store and writing them down in `rune.lock`.

use crate::compat::{compat_fits, describe_compat, describe_need};
use crate::pick::{Picks, Project, Reasons};
use crate::resolve::scope_hint;
use crate::{Error, ModStore, StoredMod, Unresolved};
use rmod::{Checksum, Compat, Limits, Package};
use rmod_api::{IndexVersion, ModIndex};
use rune_manifest::{LockedMod, Lockfile, Manifest, Source};
use scribe_resolver::{Batch, Candidate, Dependencies};
use semver::{Version, VersionReq};
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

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

/// What [`install`] did.
#[derive(Debug)]
pub struct Installed {
    /// The lockfile for the project's mods as installed.
    pub lockfile: Lockfile,
    /// Mods downloaded into the store.
    pub downloaded: Vec<StoredMod>,
}

/// Makes sure the store holds every mod that `manifest`, of the project in `project_dir`, declares by
/// version, and every one that the project's mods depend on, and returns the lockfile that pins them.
///
/// There is one version of each mod, which has to match what the project and all its mods require of it.
/// Those tried for each are, in this order:
/// - The one `lock` pins: exactly that mod (same version and content hash), downloaded from the registry
///   the lockfile names if it is not stored. Locked versions are used even when they have been yanked
///   since.
/// - Versions in the store, the newest first: with a `registry`, only copies from it or local builds
///   (`scribe store add`), the registry's first.
/// - Versions in `registry` that are not yanked, the newest first: downloaded, unless the store already
///   holds the same files from elsewhere.
///
/// `registry` is only asked for mods for which nothing in the store will do. Mods with a bare name are only
/// looked for in the store: those in registries are in a scope.
///
/// A version "works with" the project when its `compat.rune` contains every Rune version the
/// project's own allows (see [`fits`](crate::fits)); others are never picked.
///
/// `connect` opens the registry at a URL. Mods that could not be installed are reported
/// together in [`Error::Unresolved`], after the others are stored.
pub fn install<S: ModSource>(
    manifest: &Manifest,
    project_dir: &Path,
    lock: Option<&Lockfile>,
    store: &ModStore,
    registry: Option<&str>,
    connect: impl Fn(&str) -> S,
) -> Result<Installed, Error> {
    let project = Project::read(manifest, project_dir)?;
    let sources = Sources {
        store,
        lock,
        registry: registry.map(Source::registry),
        rune: rune_manifest::project_versions(manifest).map_err(Error::ProjectManifest)?,
        connect,
        indexes: RefCell::default(),
    };
    let Picks {
        picked,
        mut unresolved,
    } = project.pick(&sources)?;
    let mut locked = Vec::new();
    let mut downloaded = Vec::new();
    for module in picked {
        match sources.fetch(&module.name, module.id) {
            Ok((module, was_downloaded)) => {
                locked.push(module.locked());
                if was_downloaded {
                    downloaded.push(module);
                }
            }
            Err(reason) => {
                let name = project.alias(&module.name).unwrap_or(&module.name);
                unresolved.push(Unresolved {
                    name: name.to_owned(),
                    reason,
                });
            }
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

/// The index of a mod, or `None` if the registry has no such mod.
type Answer = Option<Rc<ModIndex>>;

/// The mods that can be installed: those pinned, in the store and in registries.
struct Sources<'a, C> {
    store: &'a ModStore,
    lock: Option<&'a Lockfile>,
    /// Where new mods are looked for.
    registry: Option<Source>,
    rune: Option<&'a VersionReq>,
    connect: C,
    /// What registries answered, by their URL and the name of the mod.
    indexes: RefCell<BTreeMap<(String, String), Answer>>,
}

/// A version of a mod that can be installed.
#[derive(Clone)]
enum Stock {
    Pinned(LockedMod),
    Stored(StoredMod),
    /// In the registry at this URL.
    Listed(String, IndexVersion),
}

impl<S: ModSource, C: Fn(&str) -> S> Sources<'_, C> {
    /// The index of the mod `name` in the registry at `url`, asked for once.
    fn index(&self, url: &str, name: &str) -> Result<Answer, String> {
        let key = (url.to_owned(), name.to_owned());
        if let Some(index) = self.indexes.borrow().get(&key) {
            return Ok(index.clone());
        }
        let index = (self.connect)(url).index(name)?.map(Rc::new);
        self.indexes.borrow_mut().insert(key, index.clone());
        Ok(index)
    }

    /// URL of the registry that new versions of the mod `name` are looked for in, if any: mods with a bare
    /// name are in none.
    fn registry_for(&self, name: &str) -> Option<&str> {
        match &self.registry {
            Some(Source::Registry(url)) if !rmod::is_valid_bare_name(name) => Some(url),
            _ => None,
        }
    }

    /// The version that `pinned` names, in the store or else in the registry it was locked from.
    fn find_pinned(&self, pinned: &LockedMod) -> Result<Stock, String> {
        if let Some(stored) = self.store.find_locked(pinned).map_err(|e| e.to_string())? {
            // The same files, perhaps stored from elsewhere: still locked to where they were.
            let source = pinned.source.clone();
            return Ok(Stock::Stored(StoredMod { source, ..stored }));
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
        let index = self
            .index(url, &pinned.name)?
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
        Ok(Stock::Listed(url.clone(), entry.clone()))
    }

    /// The stored mod that `stock` is, downloaded if needed. Also says whether it was.
    fn fetch(&self, name: &str, stock: Stock) -> Result<(StoredMod, bool), String> {
        let (url, entry) = match stock {
            Stock::Pinned(pinned) => return self.fetch(name, self.find_pinned(&pinned)?),
            Stock::Stored(stored) => return Ok((stored, false)),
            Stock::Listed(url, entry) => (url, entry),
        };
        if let Some(stored) = self
            .store
            .find_exact(name, &entry.version, &entry.content_hash)
            .map_err(|e| e.to_string())?
        {
            // The same files, stored from another registry: locked to this one.
            let source = Source::registry(&url);
            return Ok((StoredMod { source, ..stored }, false));
        }
        download(name, &entry, self.store, &(self.connect)(&url)).map(|module| (module, true))
    }
}

impl<S: ModSource, C: Fn(&str) -> S> scribe_resolver::Source for &Sources<'_, C> {
    type Id = Stock;
    type Error = String;

    fn candidates(&self, name: &str, batch: usize) -> Result<Batch<Stock>, String> {
        let candidate = |version: &Version, id| Candidate {
            version: version.clone(),
            id,
        };
        let candidates = match batch {
            0 => {
                let pinned = self.lock.and_then(|lock| lock.get(name));
                let pinned = pinned.map(|p| candidate(&p.version, Stock::Pinned(p.clone())));
                pinned.into_iter().collect()
            }
            1 => {
                // With a registry, a stored copy of the same name and version from another registry is
                // another mod: only copies from that registry, or local builds, are used.
                let registry = self
                    .registry
                    .as_ref()
                    .filter(|_| self.registry_for(name).is_some());
                let mut stored = self.store.entries(name).map_err(|e| e.to_string())?;
                stored.retain(|m| {
                    registry.is_none_or(|r| m.source == *r || m.source == Source::Local)
                });
                stored.sort_by_key(|m| Reverse((m.version.clone(), Some(&m.source) == registry)));
                let stored = stored.into_iter();
                stored
                    .map(|m| candidate(&m.version, Stock::Stored(m.clone())))
                    .collect()
            }
            2 => {
                let Some(url) = self.registry_for(name) else {
                    return Ok(None);
                };
                let index = self.index(url, name)?;
                let listed = index.iter().flat_map(|index| &index.versions);
                let mut listed: Vec<_> = listed.filter(|v| !v.yanked).collect();
                listed.sort_by(|a, b| b.version.cmp(&a.version));
                let listed = listed.into_iter();
                listed
                    .map(|v| candidate(&v.version, Stock::Listed(url.to_owned(), v.clone())))
                    .collect()
            }
            _ => return Ok(None),
        };
        Ok(Some(candidates))
    }

    fn dependencies(&self, _: &str, id: &Stock) -> Result<Option<Dependencies>, String> {
        let of_pinned;
        let id = match id {
            Stock::Pinned(pinned) => {
                of_pinned = self.find_pinned(pinned)?;
                &of_pinned
            }
            id => id,
        };
        let (compat, dependencies) = match id {
            Stock::Stored(stored) => (stored.compat(), stored.dependencies()?),
            Stock::Listed(_, entry) => (entry.compat.clone(), entry.dependencies.clone()),
            Stock::Pinned(_) => unreachable!("`find_pinned` says where it is"),
        };
        // One that does not work with the project, whose Rune requirement may have changed since it was
        // pinned, is not picked.
        Ok(compat_fits(self.rune, &compat).then_some(dependencies))
    }
}

impl<S: ModSource, C: Fn(&str) -> S> Reasons for &Sources<'_, C> {
    fn why_none(&self, name: &str, requirement: &VersionReq) -> Result<String, String> {
        let Some(url) = self.registry_for(name) else {
            let stored = self.store.entries(name).map_err(|e| e.to_string())?;
            let unfit: Vec<_> = stored
                .iter()
                .filter(|m| requirement.matches(&m.version))
                .map(|m| (m.version.clone(), m.compat()))
                .collect();
            if !unfit.is_empty() {
                return Ok(no_version_works(requirement, self.rune, unfit));
            }
            return Ok(format!(
                "no version matching `{requirement}` in {} (stored: {}){}",
                self.store.root().display(),
                list_or_none(stored.into_iter().map(|m| m.version)),
                scope_hint(name, requirement)
            ));
        };
        let Some(index) = self.index(url, name)? else {
            return Ok(format!("not found in {url}"));
        };
        let available = || index.versions.iter().filter(|v| !v.yanked);
        let unfit: Vec<_> = available()
            .filter(|v| requirement.matches(&v.version))
            .map(|v| (v.version.clone(), v.compat.clone()))
            .collect();
        if !unfit.is_empty() {
            return Ok(no_version_works(requirement, self.rune, unfit));
        }
        Ok(format!(
            "no version matching `{requirement}` in {url} (available: {})",
            list_or_none(available().map(|v| v.version.clone()))
        ))
    }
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
    // What was picked went by the index.
    if package.manifest().requirements() != entry.dependencies {
        return Err(format!(
            "{} {} does not have the dependencies the index lists",
            name, entry.version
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
