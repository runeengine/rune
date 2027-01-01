//! Picking the toolchain `rune run` starts when none is named: the newest installed one that
//! matches the project's requirement, after looking for a newer matching release and
//! installing it (see "Newer releases" in `docs/design/toolchains.md`).

use rune_manifest::MANIFEST_FILE_NAME;
use rune_toolchain::{
    Archive, CachedIndex, Dist, Error, Index, IndexSource, IndexVersion, Launch, Reason, Request,
    Selection, TARGET, Toolchain, Toolchains,
};
use semver::VersionReq;
use std::io::{BufRead, IsTerminal, Write};
use std::time::Duration;

/// Environment variable saying whether `rune run` installs runtimes: `ask` (the default),
/// `always` (without asking) or `never`.
pub const INSTALL_ENV: &str = "RUNE_TOOLCHAIN_INSTALL";

/// Environment variable that, set to anything but empty or `0`, does what `--offline` does.
pub const OFFLINE_ENV: &str = "RUNE_OFFLINE";

/// How long a downloaded index is used before it is downloaded again.
const INDEX_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// The longest looking for a release may hold up starting a project.
const INDEX_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether `rune run` installs runtimes (see [`INSTALL_ENV`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InstallPolicy {
    Ask,
    Always,
    Never,
}

impl InstallPolicy {
    fn from_env() -> Result<Self, String> {
        match std::env::var(INSTALL_ENV).as_deref().map(str::trim) {
            Err(_) | Ok("" | "ask") => Ok(Self::Ask),
            Ok("always") => Ok(Self::Always),
            Ok("never") => Ok(Self::Never),
            Ok(other) => Err(format!(
                "{INSTALL_ENV} is `{other}`: expected `ask`, `always` or `never`"
            )),
        }
    }
}

/// Whether [`OFFLINE_ENV`] asks not to look for releases.
pub fn offline_from_env() -> bool {
    std::env::var(OFFLINE_ENV).is_ok_and(|value| !matches!(value.trim(), "" | "0"))
}

/// What to do once the installed toolchains and the index are known.
#[derive(Debug, PartialEq, Eq)]
enum Plan<'a> {
    /// Run with this installed toolchain.
    Run(Selection),
    /// Install this release, or else run with `installed`, if there is one.
    Offer {
        version: &'a IndexVersion,
        archive: &'a Archive,
        installed: Option<Selection>,
    },
    /// Nothing installed matches, and nothing can be installed.
    Missing,
}

/// Decides between the installed toolchain the requirement picks and `release`, the newest
/// matching one the index lists (see [`Index::select`]).
///
/// A release is offered when nothing is installed, when it is newer than the installed
/// toolchain, and when the installed one is yanked: the release is then the one replacing it,
/// even if it is older.
fn plan<'a>(
    installed: Option<Selection>,
    release: Option<(&'a IndexVersion, &'a Archive)>,
) -> Plan<'a> {
    match (installed, release) {
        (None, None) => Plan::Missing,
        (Some(installed), None) => Plan::Run(installed),
        (installed, Some((version, archive))) => {
            let offer = installed.as_ref().is_none_or(|installed| {
                version.version != installed.toolchain.version
                    && (version.version > installed.toolchain.version
                        || installed.reason == Reason::Yanked)
            });
            match (offer, installed) {
                (false, Some(installed)) => Plan::Run(installed),
                (_, installed) => Plan::Offer {
                    version,
                    archive,
                    installed,
                },
            }
        }
    }
}

/// The toolchain to run the project in `launch` with, or `None` after reporting why there is
/// none. Looks for a newer matching release unless `offline`.
pub fn pick(
    toolchains: &Toolchains,
    launch: &Launch,
    offline: bool,
) -> Result<Option<Toolchain>, String> {
    let manifest = rune_manifest::read_manifest(&launch.project_dir).map_err(|e| e.to_string())?;
    let requirement = rune_manifest::project_versions(&manifest)
        .map_err(|e| e.to_string())?
        .cloned();
    let policy = InstallPolicy::from_env()?;
    let wanted = match &requirement {
        Some(requirement) => format!("{requirement} (from {MANIFEST_FILE_NAME})"),
        None => "any version".to_owned(),
    };

    let offline = offline || offline_from_env();
    let lookup = (!offline).then(|| look_up_index(toolchains));
    // Offline, the cached index still says which releases are yanked; nothing is installed.
    let offline_index = offline
        .then(|| Dist::from_env().ok()?.cached_index(toolchains))
        .flatten();
    let (dist, index) = match &lookup {
        Some(Ok((dist, index))) => (Some(dist), Some(&index.index)),
        _ => (None, offline_index.as_ref()),
    };

    let request = Request {
        requirement: requirement.clone(),
        yanked: index.map(yanked).unwrap_or_default(),
        ..Default::default()
    };
    let installed = toolchains.select(&request).map_err(|e| e.to_string())?;
    let any = VersionReq::STAR;
    let release = dist
        .and(index)
        .and_then(|index| index.select(requirement.as_ref().unwrap_or(&any), TARGET));

    // Problems looking are worth a word only when they leave nothing to run, or when looking
    // was possible: with no key trusted to sign an index, there is nothing to look at.
    if let Some(Err(error)) = &lookup
        && (installed.is_none() || !matches!(error, Error::NoTrustedKeys))
    {
        eprintln!("warning: could not look for runtime releases: {error}");
    }
    if let Some(Ok((
        _,
        CachedIndex {
            source: IndexSource::Stale(error),
            ..
        },
    ))) = &lookup
    {
        eprintln!("warning: could not look for new runtime releases: {error}");
    }

    let selection = match plan(installed, release) {
        Plan::Run(selection) => selection,
        Plan::Missing => {
            eprintln!("error: no installed toolchain matches {wanted}");
            let hint = requirement
                .as_ref()
                .map_or("VERSION".to_owned(), ToString::to_string);
            eprintln!("install one with `rune toolchain install {hint}`");
            return Ok(None);
        }
        Plan::Offer {
            version,
            archive,
            installed,
        } => {
            let dist = dist.expect("a release comes from an index, so from a server");
            match offer(
                toolchains,
                dist,
                version,
                archive,
                installed.as_ref(),
                &wanted,
                policy,
            ) {
                Some(toolchain) => return Ok(Some(toolchain)),
                None => match installed {
                    Some(installed) => installed,
                    None => return Ok(None),
                },
            }
        }
    };
    if selection.reason == Reason::Yanked {
        eprintln!(
            "warning: rune-rt {} is yanked, and no other installed runtime matches {wanted}",
            selection.toolchain.version
        );
    }
    Ok(Some(selection.toolchain))
}

/// The distribution server and its index, downloaded at most once a day.
fn look_up_index(toolchains: &Toolchains) -> Result<(Dist, CachedIndex), Error> {
    let dist = Dist::from_env()?.with_timeout(INDEX_TIMEOUT);
    let index = dist.index_cached(toolchains, INDEX_MAX_AGE)?;
    Ok((dist, index))
}

/// The releases `index` marks yanked.
pub fn yanked(index: &Index) -> std::collections::BTreeSet<semver::Version> {
    index
        .versions
        .iter()
        .filter(|version| version.yanked)
        .map(|version| version.version.clone())
        .collect()
}

/// Offers to install `version`, as `policy` says, and installs it if accepted. `None` when
/// it is not installed, after saying why.
fn offer(
    toolchains: &Toolchains,
    dist: &Dist,
    version: &IndexVersion,
    archive: &Archive,
    installed: Option<&Selection>,
    wanted: &str,
    policy: InstallPolicy,
) -> Option<Toolchain> {
    let size = format!("{:.1} MB", archive.size as f64 / 1_000_000.0);
    let available = match installed {
        Some(installed) if installed.reason == Reason::Yanked => format!(
            "rune-rt {} replaces the installed {}, which is yanked",
            version.version, installed.toolchain.version
        ),
        Some(installed) => format!(
            "rune-rt {} is available (installed: {})",
            version.version, installed.toolchain.version
        ),
        None => format!(
            "no installed runtime matches {wanted}; rune-rt {} does",
            version.version
        ),
    };
    let interactive = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    let accepted = match policy {
        InstallPolicy::Always => true,
        InstallPolicy::Ask if interactive => ask(&format!("{available}. Install it ({size})?")),
        InstallPolicy::Ask | InstallPolicy::Never => {
            eprintln!("note: {available}");
            eprintln!(
                "install it with `rune toolchain install ={}`, or set {INSTALL_ENV}=always",
                version.version
            );
            false
        }
    };
    if !accepted {
        if installed.is_none() {
            eprintln!("error: no installed toolchain matches {wanted}");
        }
        return None;
    }

    eprintln!("downloading {} ({size})", archive.file);
    match toolchains.install(dist, version, archive) {
        Ok(installation) => {
            eprintln!("installed rune-rt {}", version.version);
            Some(installation.toolchain)
        }
        Err(error) => {
            match installed {
                Some(installed) => eprintln!(
                    "warning: failed to install rune-rt {}: {error}; running {}",
                    version.version, installed.toolchain.version
                ),
                None => eprintln!(
                    "error: failed to install rune-rt {}: {error}",
                    version.version
                ),
            }
            None
        }
    }
}

/// Asks a yes or no question on the terminal; yes unless answered otherwise.
fn ask(question: &str) -> bool {
    eprint!("{question} [Y/n] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    if std::io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "" | "y" | "yes"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn toolchain(version: &str) -> Toolchain {
        Toolchain {
            features: Vec::new(),
            version: version.parse().unwrap(),
            contracts: vec![1],
            dir: "toolchain".into(),
            executable: "toolchain/rune-rt".into(),
            link: None,
        }
    }

    fn installed(version: &str, reason: Reason) -> Option<Selection> {
        Some(Selection {
            toolchain: toolchain(version),
            reason,
        })
    }

    fn release(version: &str) -> (IndexVersion, Archive) {
        let archive = Archive {
            file: format!("rune-runtime-{version}.tar.gz"),
            sha256: "0".repeat(64),
            size: 1,
        };
        let version = IndexVersion {
            version: version.parse().unwrap(),
            contracts: vec![1],
            yanked: false,
            targets: BTreeMap::new(),
        };
        (version, archive)
    }

    fn offered(plan: Plan) -> Option<String> {
        match plan {
            Plan::Offer { version, .. } => Some(version.version.to_string()),
            _ => None,
        }
    }

    #[test]
    fn runs_the_installed_one_when_nothing_is_newer() {
        let (version, archive) = release("0.3.2");
        let plan = plan(
            installed("0.3.2", Reason::Newest),
            Some((&version, &archive)),
        );
        assert_eq!(plan, Plan::Run(installed("0.3.2", Reason::Newest).unwrap()));
        assert_eq!(
            super::plan(installed("0.3.2", Reason::Newest), None),
            Plan::Run(installed("0.3.2", Reason::Newest).unwrap())
        );
    }

    #[test]
    fn offers_a_newer_release() {
        let (version, archive) = release("0.3.3");
        let plan = plan(
            installed("0.3.2", Reason::Newest),
            Some((&version, &archive)),
        );
        assert_eq!(offered(plan).as_deref(), Some("0.3.3"));
    }

    #[test]
    fn offers_a_release_when_nothing_is_installed() {
        let (version, archive) = release("0.3.3");
        assert_eq!(
            offered(plan(None, Some((&version, &archive)))).as_deref(),
            Some("0.3.3")
        );
        assert_eq!(plan(None, None), Plan::Missing);
    }

    #[test]
    fn replaces_a_yanked_installed_release() {
        // 0.3.3 is installed but yanked: 0.3.2, the newest release that is not, replaces it.
        let (version, archive) = release("0.3.2");
        let plan = plan(
            installed("0.3.3", Reason::Yanked),
            Some((&version, &archive)),
        );
        assert_eq!(offered(plan).as_deref(), Some("0.3.2"));
    }

    #[test]
    fn keeps_a_yanked_release_pinned_exactly() {
        // `=0.3.3` picks the yanked 0.3.3 from the index too: nothing replaces it.
        let (version, archive) = release("0.3.3");
        let plan = plan(
            installed("0.3.3", Reason::Yanked),
            Some((&version, &archive)),
        );
        assert_eq!(plan, Plan::Run(installed("0.3.3", Reason::Yanked).unwrap()));
    }
}
