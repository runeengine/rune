//! Whether a project's Rune requirement fits the Rune versions its mods work with.
//!
//! A project runs with any runtime its own `compat.rune` requirement allows (see
//! `docs/design/toolchains.md`), so every such version must be one each mod's `compat.rune`
//! allows: the project's requirement must be contained in the mod's.

use crate::ResolvedMod;
use rmod::Compat;
use rune_manifest::rune_versions;
use semver::{Comparator, Op, Version, VersionReq};
use std::fmt;

/// A mod whose `compat.rune` does not contain the project's requirement, or that is not for Rune.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incompatible {
    pub name: String,
    pub version: Version,
    pub compat: Compat,
}

impl fmt::Display for Incompatible {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "mod `{}` {} {}",
            self.name,
            self.version,
            describe_compat(&self.compat)
        )
    }
}

/// The mods in `mods` that are not for Rune, or whose `compat.rune` does not contain
/// `requirement`, the project's own (`None` allows any version, which only a mod without
/// `[compat]` contains).
pub fn incompatible_mods(
    requirement: Option<&VersionReq>,
    mods: &[ResolvedMod],
) -> Vec<Incompatible> {
    mods.iter()
        .filter(|module| !compat_fits(requirement, &module.compat))
        .map(|module| Incompatible {
            name: module.name.clone(),
            version: module.version.clone(),
            compat: module.compat.clone(),
        })
        .collect()
}

/// Whether every version `requirement` allows is one `compat` allows. Only releases are
/// considered: pre-releases are not published as runtimes a requirement picks.
pub fn fits(requirement: Option<&VersionReq>, compat: &VersionReq) -> bool {
    requirement
        .map_or_else(Range::all, Range::of)
        .within(&Range::of(compat))
}

/// Whether a mod with `compat` may be used by a project with `requirement`: see [`fits`].
pub(crate) fn compat_fits(requirement: Option<&VersionReq>, compat: &Compat) -> bool {
    match rune_versions(compat) {
        Ok(Some(rune)) => fits(requirement, &rune),
        Ok(None) => true,
        Err(_) => false,
    }
}

/// Which Rune versions a mod with `compat` works with, for messages.
pub(crate) fn describe_compat(compat: &Compat) -> String {
    match rune_versions(compat) {
        Ok(Some(rune)) => format!("works with Rune {rune}"),
        Ok(None) => "works with any Rune version".to_owned(),
        Err(e) => e.to_string(),
    }
}

/// What a project with `requirement` needs of its mods, for messages.
pub(crate) fn describe_need(requirement: Option<&VersionReq>) -> String {
    match requirement {
        Some(requirement) => format!("every Rune version `{requirement}` allows"),
        None => "any Rune version (rune.toml has no `rune` in [compat])".to_owned(),
    }
}

/// The releases from `start` (inclusive) up to `end` (exclusive; `None` is unbounded).
///
/// Every requirement is a conjunction of comparators, each of which allows one such range,
/// so a requirement also allows one: their intersection.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Range {
    start: Version,
    end: Option<Version>,
}

impl Range {
    fn all() -> Self {
        Self {
            start: Version::new(0, 0, 0),
            end: None,
        }
    }

    fn of(requirement: &VersionReq) -> Self {
        requirement
            .comparators
            .iter()
            .map(Self::of_comparator)
            .fold(Self::all(), |a, b| Self {
                start: a.start.max(b.start),
                end: match (a.end, b.end) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                },
            })
    }

    fn is_empty(&self) -> bool {
        self.end.as_ref().is_some_and(|end| *end <= self.start)
    }

    /// Whether every release in `self` is in `other`.
    fn within(&self, other: &Self) -> bool {
        self.is_empty()
            || (other.start <= self.start
                && match (&self.end, &other.end) {
                    (_, None) => true,
                    (None, Some(_)) => false,
                    (Some(end), Some(other)) => end <= other,
                })
    }

    fn of_comparator(comparator: &Comparator) -> Self {
        let major = comparator.major;
        let (minor, patch) = (comparator.minor, comparator.patch);
        let lowest = Version::new(major, minor.unwrap_or(0), patch.unwrap_or(0));
        // The first release after every version the comparator's partial version stands
        // for: `1.2.3` -> 1.2.4, `1.2` -> 1.3.0, `1` -> 2.0.0.
        let after = match (minor, patch) {
            (Some(minor), Some(patch)) => Version::new(major, minor, patch + 1),
            (Some(minor), None) => Version::new(major, minor + 1, 0),
            (None, _) => Version::new(major + 1, 0, 0),
        };
        let range = |start: Version, end: Option<Version>| Self { start, end };
        match comparator.op {
            Op::Exact | Op::Wildcard => range(lowest, Some(after)),
            Op::Greater => range(after, None),
            Op::GreaterEq => range(lowest, None),
            Op::Less => range(Version::new(0, 0, 0), Some(lowest)),
            Op::LessEq => range(Version::new(0, 0, 0), Some(after)),
            Op::Tilde => {
                let end = match minor {
                    Some(minor) => Version::new(major, minor + 1, 0),
                    None => Version::new(major + 1, 0, 0),
                };
                range(lowest, Some(end))
            }
            // The leftmost non-zero part may not change; with only zeros given, the last
            // part given may not.
            Op::Caret => {
                let end = match (major, minor, patch) {
                    (0, Some(0), Some(patch)) => Version::new(0, 0, patch + 1),
                    (0, Some(minor), _) => Version::new(0, minor + 1, 0),
                    (major, _, _) => Version::new(major + 1, 0, 0),
                };
                range(lowest, Some(end))
            }
            // `Op` is non-exhaustive: an operator this code does not know is taken to allow
            // nothing.
            _ => range(lowest.clone(), Some(lowest)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fits_str(requirement: &str, compat: &str) -> bool {
        let requirement = (requirement != "any").then(|| VersionReq::parse(requirement).unwrap());
        fits(requirement.as_ref(), &VersionReq::parse(compat).unwrap())
    }

    #[test]
    fn ranges_match_semver() {
        // Every comparator's range holds exactly the releases it matches, around its edges.
        let requirements = [
            "=1.2.3",
            "=1.2",
            "=1",
            ">1.2.3",
            ">1.2",
            ">1",
            ">=1.2.3",
            ">=1.2",
            ">=1",
            "<1.2.3",
            "<1.2",
            "<1",
            "<=1.2.3",
            "<=1.2",
            "<=1",
            "~1.2.3",
            "~1.2",
            "~1",
            "^1.2.3",
            "^1.2",
            "^1",
            "^0.2.3",
            "^0.2",
            "^0.0.3",
            "^0.0",
            "^0",
            "1.*",
            "1.2.*",
            "*",
            ">=1.2, <1.5",
        ];
        let mut versions = Vec::new();
        for major in 0..3 {
            for minor in 0..5 {
                for patch in 0..5 {
                    versions.push(Version::new(major, minor, patch));
                }
            }
        }
        for requirement in requirements {
            let parsed = VersionReq::parse(requirement).unwrap();
            let range = Range::of(&parsed);
            for version in &versions {
                let in_range =
                    range.start <= *version && range.end.as_ref().is_none_or(|end| version < end);
                assert_eq!(
                    in_range,
                    parsed.matches(version),
                    "{requirement} and {version}"
                );
            }
        }
    }

    #[test]
    fn a_requirement_fits_a_wider_compat() {
        assert!(fits_str("0.3", "0.3"));
        assert!(fits_str("0.3.2", "0.3"));
        assert!(fits_str("=0.3.2", ">=0.3, <0.5"));
        assert!(fits_str("0.4", ">=0.3, <0.5"));
        assert!(fits_str("1.2", "1"));
        assert!(fits_str(">=1.2", ">=1"));
    }

    #[test]
    fn a_requirement_reaching_past_compat_does_not_fit() {
        // A project on 0.3 may run with 0.3.0, which a mod for 0.3.2 and later rejects.
        assert!(!fits_str("0.3", "0.3.2"));
        assert!(!fits_str("0.3", "0.4"));
        assert!(!fits_str(">=0.3", "0.3"));
        assert!(!fits_str("1", "1.2"));
        assert!(!fits_str("any", "0.3"));
    }
}
