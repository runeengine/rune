//! Picking the toolchain a project runs with.

use crate::{Error, Toolchain, Toolchains, is_valid_link_name};
use semver::{Version, VersionReq};
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

/// A toolchain named on the command line (`rune +0.4 run`, `rune +dev run`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Override {
    /// The newest installed toolchain that matches.
    Version(VersionReq),
    /// The toolchain linked under this name.
    Link(String),
}

impl FromStr for Override {
    type Err = Error;

    /// Reads a version requirement, or else a link name. Link names never read as version
    /// requirements, so the two cannot be confused.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Ok(requirement) = VersionReq::parse(s) {
            Ok(Self::Version(requirement))
        } else if is_valid_link_name(s) {
            Ok(Self::Link(s.to_owned()))
        } else {
            Err(Error::InvalidOverride(s.to_owned()))
        }
    }
}

impl fmt::Display for Override {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Version(requirement) => requirement.fmt(f),
            Self::Link(name) => f.write_str(name),
        }
    }
}

/// What a project asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Request {
    /// The toolchain given on the command line. It replaces the project's requirement.
    pub override_toolchain: Option<Override>,
    /// Versions the project works with, from `rune.toml`. `None` accepts any version.
    pub requirement: Option<VersionReq>,
    /// Releases the distribution server's index marks yanked. The requirement picks one only
    /// when no other installed toolchain matches; an override ignores this.
    pub yanked: BTreeSet<Version>,
}

/// The toolchain picked for a [`Request`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub toolchain: Toolchain,
    pub reason: Reason,
}

/// Why a toolchain was picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// Named on the command line: the newest installed one that matches, or a link.
    Override,
    /// The newest installed one that matches the project's requirement.
    Newest,
    /// The newest installed one that matches the project's requirement, which is yanked:
    /// no installed toolchain that is not matches.
    Yanked,
}

impl Toolchains {
    /// Picks the toolchain for `request`:
    ///
    /// 1. With an override, the linked toolchain it names, or the newest installed toolchain
    ///    that matches it.
    /// 2. Otherwise the newest installed toolchain that matches the requirement and is not
    ///    yanked, or else the newest yanked one that matches.
    ///
    /// Linked toolchains are only ever picked by name: a local build is never taken for the
    /// release of the same version. Installed toolchains are only picked if this front can
    /// start them (see [`Toolchain::contract`]); a linked one is returned whatever it speaks,
    /// for the caller to report. `None` means a matching toolchain has to be installed first.
    pub fn select(&self, request: &Request) -> Result<Option<Selection>, Error> {
        if let Some(Override::Link(name)) = &request.override_toolchain {
            let toolchain = self
                .linked(name)?
                .ok_or_else(|| Error::UnknownLink(name.clone()))?;
            return Ok(Some(Selection {
                toolchain,
                reason: Reason::Override,
            }));
        }

        let installed = self.startable()?;
        if let Some(Override::Version(requirement)) = &request.override_toolchain {
            return Ok(matching(&installed, Some(requirement))
                .next()
                .map(|toolchain| Selection {
                    toolchain: toolchain.clone(),
                    reason: Reason::Override,
                }));
        }
        Ok(
            pick(&installed, request.requirement.as_ref(), &request.yanked).map(
                |(toolchain, reason)| Selection {
                    toolchain: toolchain.clone(),
                    reason,
                },
            ),
        )
    }

    /// The installed toolchains that none of `requirements` would pick, given the releases
    /// that are `yanked`: what `rune toolchain gc` removes, oldest first.
    ///
    /// Whatever the requirements, the toolchain picked for a project without one (the newest
    /// that is not yanked) is kept. Toolchains this front cannot start are never picked, so
    /// they are among those returned.
    pub fn unused<'a>(
        &self,
        requirements: impl IntoIterator<Item = Option<&'a VersionReq>>,
        yanked: &BTreeSet<Version>,
    ) -> Result<Vec<Toolchain>, Error> {
        let startable = self.startable()?;
        let kept: BTreeSet<&Version> = std::iter::once(None)
            .chain(requirements)
            .filter_map(|requirement| pick(&startable, requirement, yanked))
            .map(|(toolchain, _)| &toolchain.version)
            .collect();
        Ok(self
            .list()?
            .into_iter()
            .filter(|toolchain| !kept.contains(&toolchain.version))
            .collect())
    }

    /// Installed toolchains this front can start, oldest first.
    fn startable(&self) -> Result<Vec<Toolchain>, Error> {
        Ok(self
            .list()?
            .into_iter()
            .filter(|toolchain| toolchain.contract().is_some())
            .collect())
    }
}

/// The toolchain in `installed` (oldest first) that `requirement` picks: the newest that
/// matches and is not yanked, or else the newest yanked one that matches.
fn pick<'a>(
    installed: &'a [Toolchain],
    requirement: Option<&'a VersionReq>,
    yanked: &BTreeSet<Version>,
) -> Option<(&'a Toolchain, Reason)> {
    match matching(installed, requirement).find(|toolchain| !yanked.contains(&toolchain.version)) {
        Some(toolchain) => Some((toolchain, Reason::Newest)),
        None => matching(installed, requirement)
            .next()
            .map(|toolchain| (toolchain, Reason::Yanked)),
    }
}

/// The toolchains in `installed` (oldest first) that match `requirement`, newest first.
fn matching<'a>(
    installed: &'a [Toolchain],
    requirement: Option<&'a VersionReq>,
) -> impl Iterator<Item = &'a Toolchain> {
    installed
        .iter()
        .rev()
        .filter(move |toolchain| requirement.is_none_or(|req| req.matches(&toolchain.version)))
}
