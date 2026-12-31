//! Picking a version of each mod that a project needs, from wherever they come: what [`install`](crate::install)
//! and [`resolve`](crate::resolve) have in common.

use crate::{Error, Unresolved};
use rune_manifest::Manifest;
use scribe_resolver::{Error as Failure, Fixed, Picked, Requirement, Resolver, Source};
use semver::VersionReq;
use std::path::{Path, PathBuf};

/// What the messages of a source say.
pub(crate) trait Reasons {
    /// Why there is no version of the mod `name` that matches `requirement` and that the project can use.
    fn why_none(&self, name: &str, requirement: &VersionReq) -> Result<String, String>;
}

/// The mods that a project declares.
pub(crate) struct Project {
    /// Those with a `path`.
    pub local: Vec<LocalMod>,
    /// Those with a version.
    declared: Vec<Declared>,
    /// Those with a `path` that cannot be read.
    unresolved: Vec<Unresolved>,
}

pub(crate) struct LocalMod {
    pub alias: String,
    pub dir: PathBuf,
    pub fixed: Fixed,
}

/// What [`Project::pick`] found.
pub(crate) struct Picks<Id> {
    /// Those that could be picked: none if they do not fit together.
    pub picked: Vec<Picked<Id>>,
    pub unresolved: Vec<Unresolved>,
}

struct Declared {
    alias: String,
    name: String,
    requirement: VersionReq,
}

impl Project {
    /// Reads what `manifest`, of the project in `project_dir`, declares, with the `rmod.toml` of the mods
    /// that are given by `path`.
    pub fn read(manifest: &Manifest, project_dir: &Path) -> Result<Self, Error> {
        let project_dir = std::path::absolute(project_dir).map_err(|source| Error::Io {
            path: project_dir.to_path_buf(),
            source,
        })?;
        let mut project = Self {
            local: Vec::new(),
            declared: Vec::new(),
            unresolved: Vec::new(),
        };
        for (alias, dependency) in &manifest.mods {
            if let Some(name) = dependency.name(alias) {
                let requirement = dependency.version();
                project.declared.push(Declared {
                    alias: alias.clone(),
                    name: name.to_owned(),
                    requirement: requirement
                        .expect("mods in rune.toml have a version or a path")
                        .clone(),
                });
                continue;
            }
            let path = dependency.path().expect("only mods with one have no name");
            match read_local(&project_dir.join(path), dependency.version()) {
                Ok(fixed) => project.local.push(LocalMod {
                    alias: alias.clone(),
                    dir: project_dir.join(path),
                    fixed,
                }),
                Err(reason) => project.unresolved.push(Unresolved {
                    name: alias.clone(),
                    reason,
                }),
            }
        }
        project.refuse_twice();
        Ok(project)
    }

    /// `rune.toml` can only tell that two are the same mod for those it names; what a `path` mod is
    /// called is known now.
    fn refuse_twice(&mut self) {
        for module in std::mem::take(&mut self.local) {
            match self.alias(&module.fixed.name) {
                Some(other) => self.unresolved.push(Unresolved {
                    reason: format!("is the same mod as `{other}`, `{}`", module.fixed.name),
                    name: module.alias,
                }),
                None => self.local.push(module),
            }
        }
    }

    /// Picks from `source` a version of each mod that the project declares with one, and of those that all
    /// its mods depend on.
    pub fn pick<S>(&self, source: S) -> Result<Picks<S::Id>, Error>
    where
        S: Source<Error = String> + Reasons,
    {
        let mut unresolved = self.unresolved.clone();
        let mut resolver = Resolver::new(source);
        let mut required = Vec::new();
        for module in &self.declared {
            match why_none(&mut resolver, &module.name, &module.requirement) {
                None => required.push((module.name.clone(), module.requirement.clone())),
                Some(reason) => unresolved.push(Unresolved {
                    name: module.alias.clone(),
                    reason,
                }),
            }
        }
        let fixed: Vec<_> = self.local.iter().map(|m| m.fixed.clone()).collect();
        let (name, reason) = match resolver.resolve(&fixed, &required) {
            Ok(picked) => return Ok(Picks { picked, unresolved }),
            Err(Failure::TooHard) => return Err(Error::TooHard),
            Err(Failure::Source { name, error }) => (name, error),
            Err(Failure::Unmet {
                name,
                requirements,
                fixed,
            }) => {
                let reason = match fixed {
                    Some(version) => format!(
                        "is {version} in the project, but these versions are required: {}",
                        scribe_resolver::list(&requirements)
                    ),
                    None => why_unmet(&mut resolver, &name, &requirements),
                };
                (name, reason)
            }
        };
        let name = self.alias(&name).unwrap_or(&name);
        // One that has no version for the project itself was reported above.
        if !unresolved.iter().any(|other| other.name == name) {
            unresolved.push(Unresolved {
                name: name.to_owned(),
                reason,
            });
        }
        Ok(Picks {
            picked: Vec::new(),
            unresolved,
        })
    }

    /// What the project calls the mod `name`, if it declares it.
    pub fn alias(&self, name: &str) -> Option<&str> {
        let declared = self.declared.iter().find(|module| module.name == name);
        let local = || self.local.iter().find(|module| module.fixed.name == name);
        declared
            .map(|module| &module.alias)
            .or_else(|| local().map(|module| &module.alias))
            .map(String::as_str)
    }
}

/// Reads the `rmod.toml` of the mod in `dir`, whose version has to match `requirement`, if there is one.
fn read_local(dir: &Path, requirement: Option<&VersionReq>) -> Result<Fixed, String> {
    let manifest = rmod::Manifest::from_mod_dir(dir).map_err(|e| e.to_string())?;
    let dependencies = manifest.requirements();
    let rmod::ModInfo { name, version, .. } = manifest.module;
    if let Some(requirement) = requirement.filter(|r| !r.matches(&version)) {
        return Err(format!(
            "{} is version {version}, which does not match `{requirement}`",
            dir.display()
        ));
    }
    Ok(Fixed {
        name,
        version,
        dependencies,
    })
}

/// Why the project can use no version of `name` that matches `requirement`, or `None` if it can.
fn why_none<S>(resolver: &mut Resolver<S>, name: &str, requirement: &VersionReq) -> Option<String>
where
    S: Source<Error = String> + Reasons,
{
    match resolver.has(name, requirement) {
        Ok(true) => None,
        Ok(false) => {
            let reason = resolver.source().why_none(name, requirement);
            Some(reason.unwrap_or_else(|e| e))
        }
        Err(e) => Some(e),
    }
}

/// Why no version of `name` meets `requirements`.
fn why_unmet<S>(resolver: &mut Resolver<S>, name: &str, requirements: &[Requirement]) -> String
where
    S: Source<Error = String> + Reasons,
{
    // Perhaps one of them has none, whatever the others are.
    for required in requirements {
        if let Some(reason) = why_none(resolver, name, &required.requirement) {
            return match &required.by {
                Some((by, version)) => format!("required by `{by}` {version}: {reason}"),
                None => reason,
            };
        }
    }
    format!(
        "a project has one version of each mod, and none meets all that is required: {}",
        scribe_resolver::list(requirements)
    )
}
