//! Dependency resolver for scribe: picks one version of each mod that a project needs, itself or
//! through other mods, so that every requirement on it is met.
//!
//! It does no I/O. Which versions there are, and what each depends on, is asked of a [`Source`], and
//! only once it matters: a mod that is already on the machine need not be looked up elsewhere.
//!
//! The first choice of the source is taken wherever it can be. Where mods do not fit together, the last
//! pick that has to do with it is changed (backtracking with conflict sets), so an answer is found
//! whenever there is one, unless the search takes too long ([`Error::TooHard`]).

use semver::{Version, VersionReq};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::rc::Rc;

/// The mods that one depends on, by their own names.
pub type Dependencies = BTreeMap<String, VersionReq>;

/// Versions of a mod, the preferred ones first, or `None` if there are no more.
pub type Batch<Id> = Option<Vec<Candidate<Id>>>;

/// How many versions are tried before giving up.
const MAX_TRIES: usize = 100_000;

/// Where mods come from.
pub trait Source {
    /// What the source knows a version by.
    type Id: Clone;
    /// Why the source could not answer. It ends the search.
    type Error;

    /// Versions of the mod `name`, the preferred ones first. The source can have several batches, counted
    /// from 0. The next is only asked for if nothing in those before will do. `None` after the last.
    fn candidates(&self, name: &str, batch: usize) -> Result<Batch<Self::Id>, Self::Error>;

    /// What the version `id` of the mod `name` depends on, or `None` if the project cannot use it. Only asked
    /// for a version that matches what is required of it.
    fn dependencies(&self, name: &str, id: &Self::Id) -> Result<Option<Dependencies>, Self::Error>;
}

/// A version that could be picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate<Id> {
    pub version: Version,
    pub id: Id,
}

/// A mod of which there is only one version to choose, such as one in the project's own directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fixed {
    pub name: String,
    pub version: Version,
    pub dependencies: Dependencies,
}

/// A mod that was picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picked<Id> {
    pub name: String,
    pub version: Version,
    pub id: Id,
}

/// What one mod, or the project, requires of another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirement {
    /// The name and version of the mod that requires it, `None` for the project.
    pub by: Option<(String, Version)>,
    pub requirement: VersionReq,
}

/// Why no versions were picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error<E> {
    /// The source could not answer about the mod `name`.
    Source { name: String, error: E },
    /// No version of the mod `name` that the project can use meets all of `requirements`.
    Unmet {
        name: String,
        requirements: Vec<Requirement>,
        /// The version there has to be, if the mod is [`Fixed`].
        fixed: Option<Version>,
    },
    /// The mods may fit together, but trying took too long.
    TooHard,
}

impl fmt::Display for Requirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.by {
            Some((name, version)) => write!(f, "`{}` by `{name}` {version}", self.requirement),
            None => write!(f, "`{}` by the project", self.requirement),
        }
    }
}

impl<E: fmt::Display> fmt::Display for Error<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source { name, error } => write!(f, "mod `{name}`: {error}"),
            Self::Unmet {
                name,
                requirements,
                fixed,
            } => {
                match fixed {
                    Some(version) => write!(f, "mod `{name}` is {version}, but required are ")?,
                    None => write!(f, "no version of mod `{name}` meets what is required: ")?,
                }
                f.write_str(&list(requirements))
            }
            Self::TooHard => f.write_str(
                "it takes too long to find versions that fit together; require some more exactly",
            ),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for Error<E> {}

/// `requirements` in one line, for messages.
pub fn list(requirements: &[Requirement]) -> String {
    let all: Vec<_> = requirements.iter().map(ToString::to_string).collect();
    all.join(", ")
}

/// Batches of candidates that were asked for, and what those that were tried depend on.
struct Known<Id> {
    candidates: Vec<Candidate<Id>>,
    /// By the place in `candidates`.
    dependencies: HashMap<usize, Option<Rc<Dependencies>>>,
    batches: usize,
    is_all: bool,
}

/// Picks mods from a [`Source`]. It is asked for each thing once, however often [`resolve`](Self::resolve) needs
/// it.
pub struct Resolver<S: Source> {
    source: S,
    known: HashMap<String, Known<S::Id>>,
}

/// A mod that is picked for now.
struct Pick {
    name: String,
    version: Version,
    dependencies: Rc<Dependencies>,
}

/// The search for a version of one mod. Those above it in the stack were begun after it was picked.
struct Search {
    name: String,
    /// The place of the candidate to try next.
    next: usize,
    /// The place of the one that is picked.
    picked: usize,
    /// The mods whose picks ruled some candidate out.
    conflicts: BTreeSet<String>,
    /// Why the preferred candidate was ruled out.
    reason: Option<Unmet>,
}

struct Unmet {
    name: String,
    requirements: Vec<Requirement>,
    fixed: Option<Version>,
}

impl<S: Source> Resolver<S> {
    pub fn new(source: S) -> Self {
        Self {
            source,
            known: HashMap::new(),
        }
    }

    pub fn source(&self) -> &S {
        &self.source
    }

    /// Whether the project can use some version of `name` that matches `requirement`, whatever that depends on.
    pub fn has(&mut self, name: &str, requirement: &VersionReq) -> Result<bool, S::Error> {
        let mut at = 0;
        while let Some(candidate) = self.candidate(name, at)? {
            if requirement.matches(&candidate.version) && self.dependencies(name, at)?.is_some() {
                return Ok(true);
            }
            at += 1;
        }
        Ok(false)
    }

    /// Picks a version of each mod in `required`, which are what the project requires by itself, and of all
    /// that these and those in `fixed` depend on. The names in `fixed` must differ. They are not in the
    /// answer, which is sorted by name.
    pub fn resolve(
        &mut self,
        fixed: &[Fixed],
        required: &[(String, VersionReq)],
    ) -> Result<Vec<Picked<S::Id>>, Error<S::Error>> {
        let mut picks: Vec<Pick> = fixed
            .iter()
            .map(|module| Pick {
                name: module.name.clone(),
                version: module.version.clone(),
                dependencies: Rc::new(module.dependencies.clone()),
            })
            .collect();
        // What is fixed fits, or nothing does.
        for pick in &picks {
            let requirements = requirements(&pick.name, required, &picks);
            if !meets(&pick.version, &requirements) {
                return Err(Error::Unmet {
                    name: pick.name.clone(),
                    requirements,
                    fixed: Some(pick.version.clone()),
                });
            }
        }

        let mut searches: Vec<Search> = Vec::new();
        let mut tries = 0;
        while let Some(name) = next_name(required, &picks) {
            searches.push(Search {
                name,
                next: 0,
                picked: 0,
                conflicts: BTreeSet::new(),
                reason: None,
            });
            // Each turn picks a version for the last search, or gives it up for an earlier one.
            loop {
                let search = searches.last_mut().expect("one was added or is left");
                let requirements = requirements(&search.name, required, &picks);
                if let Some(pick) =
                    self.pick(search, &requirements, required, &picks, fixed, &mut tries)?
                {
                    picks.push(pick);
                    break;
                }

                let search = searches.pop().expect("it was there above");
                let mut conflicts = search.conflicts;
                let by = requirements.iter().filter_map(|r| r.by.as_ref());
                conflicts.extend(by.map(|(name, _)| name.clone()));
                let reason = search.reason.unwrap_or(Unmet {
                    name: search.name.clone(),
                    requirements,
                    fixed: None,
                });
                // Another version of a mod that has nothing to do with it would not help.
                while searches
                    .last()
                    .is_some_and(|earlier| !conflicts.contains(&earlier.name))
                {
                    searches.pop();
                    picks.pop();
                }
                let Some(earlier) = searches.last_mut() else {
                    return Err(Error::Unmet {
                        name: reason.name,
                        requirements: reason.requirements,
                        fixed: reason.fixed,
                    });
                };
                picks.pop();
                conflicts.remove(&earlier.name);
                earlier.conflicts.extend(conflicts);
                earlier.reason.get_or_insert(reason);
            }
        }

        let mut picked: Vec<_> = searches
            .into_iter()
            .map(|search| {
                let Candidate { version, id } =
                    self.known[&search.name].candidates[search.picked].clone();
                Picked {
                    name: search.name,
                    version,
                    id,
                }
            })
            .collect();
        picked.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(picked)
    }

    /// The next candidate of `search` that fits `picks`, and meets `requirements`, which these have.
    fn pick(
        &mut self,
        search: &mut Search,
        requirements: &[Requirement],
        required: &[(String, VersionReq)],
        picks: &[Pick],
        fixed: &[Fixed],
        tries: &mut usize,
    ) -> Result<Option<Pick>, Error<S::Error>> {
        let name = search.name.clone();
        let failed = |error| Error::Source {
            name: name.clone(),
            error,
        };
        while let Some(Candidate { version, .. }) =
            self.candidate(&name, search.next).map_err(failed)?
        {
            let at = search.next;
            search.next += 1;
            *tries += 1;
            if *tries > MAX_TRIES {
                return Err(Error::TooHard);
            }
            if !meets(&version, requirements) {
                continue;
            }
            let Some(dependencies) = self.dependencies(&name, at).map_err(failed)? else {
                continue;
            };
            // What is picked already has to do for it. What is not will be searched for.
            let mut fits = true;
            for (needed, requirement) in dependencies.iter() {
                let other = picks.iter().find(|pick| pick.name == *needed);
                let picked = match other {
                    Some(other) => &other.version,
                    None if *needed == name => &version,
                    None => continue,
                };
                if requirement.matches(picked) {
                    continue;
                }
                fits = false;
                if other.is_some() {
                    search.conflicts.insert(needed.clone());
                }
                search.reason.get_or_insert_with(|| {
                    let mut all = self::requirements(needed, required, picks);
                    all.push(Requirement {
                        by: Some((name.clone(), version.clone())),
                        requirement: requirement.clone(),
                    });
                    let fixed = fixed.iter().find(|module| module.name == *needed);
                    Unmet {
                        name: needed.clone(),
                        requirements: all,
                        fixed: fixed.map(|module| module.version.clone()),
                    }
                });
            }
            if fits {
                search.picked = at;
                return Ok(Some(Pick {
                    name,
                    version,
                    dependencies,
                }));
            }
        }
        Ok(None)
    }

    /// The candidate of `name` at the place `at`, counted through all batches.
    fn candidate(&mut self, name: &str, at: usize) -> Result<Option<Candidate<S::Id>>, S::Error> {
        if !self.known.contains_key(name) {
            let known = Known {
                candidates: Vec::new(),
                dependencies: HashMap::new(),
                batches: 0,
                is_all: false,
            };
            self.known.insert(name.to_owned(), known);
        }
        let known = self.known.get_mut(name).expect("it was added");
        while known.candidates.len() <= at && !known.is_all {
            match self.source.candidates(name, known.batches)? {
                Some(batch) => known.candidates.extend(batch),
                None => known.is_all = true,
            }
            known.batches += 1;
        }
        Ok(known.candidates.get(at).cloned())
    }

    /// What the candidate of `name` at the place `at` depends on, which was asked for before.
    fn dependencies(
        &mut self,
        name: &str,
        at: usize,
    ) -> Result<Option<Rc<Dependencies>>, S::Error> {
        let known = self.known.get_mut(name).expect("it was asked for");
        if let Some(dependencies) = known.dependencies.get(&at) {
            return Ok(dependencies.clone());
        }
        let id = &known.candidates[at].id;
        let dependencies = self.source.dependencies(name, id)?.map(Rc::new);
        known.dependencies.insert(at, dependencies.clone());
        Ok(dependencies)
    }
}

/// What the project and the mods in `picks` require of the mod `name`.
fn requirements(name: &str, required: &[(String, VersionReq)], picks: &[Pick]) -> Vec<Requirement> {
    let by_project = required.iter().filter(|(other, _)| other == name);
    let by_project = by_project.map(|(_, requirement)| Requirement {
        by: None,
        requirement: requirement.clone(),
    });
    let by_mods = picks.iter().filter_map(|pick| {
        Some(Requirement {
            by: Some((pick.name.clone(), pick.version.clone())),
            requirement: pick.dependencies.get(name)?.clone(),
        })
    });
    by_project.chain(by_mods).collect()
}

fn meets(version: &Version, requirements: &[Requirement]) -> bool {
    requirements.iter().all(|r| r.requirement.matches(version))
}

/// A mod that is needed and not in `picks`, those of the project first.
fn next_name(required: &[(String, VersionReq)], picks: &[Pick]) -> Option<String> {
    let picked: BTreeSet<&str> = picks.iter().map(|pick| pick.name.as_str()).collect();
    let by_project = required.iter().map(|(name, _)| name);
    let by_mods = picks.iter().flat_map(|pick| pick.dependencies.keys());
    by_project
        .chain(by_mods)
        .find(|name| !picked.contains(name.as_str()))
        .cloned()
}
