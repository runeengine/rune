//! The tables that name runtimes, which the manifests of mods and of projects share: `[compat]` and
//! `[runtime.<name>]` (see `docs/design/rpak-format.md`).

use semver::VersionReq;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// The `[compat]` table: the runtimes something works with, any one of which is enough, and the
/// versions of each that will do. Without any, it works with every version of every runtime.
///
/// No runtime is known here: whoever reads this says which it is about. How the others write
/// versions is their own matter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    try_from = "BTreeMap<String, String>",
    into = "BTreeMap<String, String>"
)]
pub struct Compat {
    runtimes: BTreeMap<String, String>,
}

impl Compat {
    /// For the runtime `name` alone, at `versions`.
    pub fn with(name: &str, versions: &VersionReq) -> Self {
        Self {
            runtimes: BTreeMap::from([(name.to_owned(), versions.to_string())]),
        }
    }

    /// The versions of the runtime `name` it works with, `None` for any. For runtimes whose
    /// versions are semantic ones. Fails if it is only for other runtimes.
    pub fn versions_of(&self, name: &str) -> Result<Option<VersionReq>, CompatError> {
        match self.runtimes.get(name) {
            Some(versions) => match VersionReq::parse(versions) {
                Ok(requirement) => Ok(Some(requirement)),
                Err(e) => Err(CompatError::InvalidVersions {
                    runtime: name.to_owned(),
                    versions: versions.clone(),
                    reason: e.to_string(),
                }),
            },
            None if self.is_empty() => Ok(None),
            None => Err(CompatError::OtherRuntimes {
                runtime: name.to_owned(),
                others: self.runtimes.keys().cloned().collect(),
            }),
        }
    }

    /// Names of the runtimes it says it works with.
    pub fn runtimes(&self) -> impl Iterator<Item = &str> {
        self.runtimes.keys().map(String::as_str)
    }

    /// Whether it names no runtime, and so works with any.
    pub fn is_empty(&self) -> bool {
        self.runtimes.is_empty()
    }
}

impl TryFrom<BTreeMap<String, String>> for Compat {
    type Error = String;

    fn try_from(runtimes: BTreeMap<String, String>) -> Result<Self, Self::Error> {
        check_names(runtimes.keys())?;
        Ok(Self { runtimes })
    }
}

impl From<Compat> for BTreeMap<String, String> {
    fn from(compat: Compat) -> Self {
        compat.runtimes
    }
}

/// Why something does not work with a runtime, by its [`Compat`]. Written to follow what it is
/// about, as in "the project works with ...".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompatError {
    /// It works with others, but not with `runtime`.
    OtherRuntimes {
        runtime: String,
        others: Vec<String>,
    },
    /// What it says of `runtime` is not a version requirement.
    InvalidVersions {
        runtime: String,
        versions: String,
        reason: String,
    },
}

impl fmt::Display for CompatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherRuntimes { runtime, others } => {
                write!(
                    f,
                    "works with `{}`, not with `{runtime}`",
                    others.join("`, `")
                )
            }
            Self::InvalidVersions {
                runtime,
                versions,
                reason,
            } => write!(
                f,
                "works with `{runtime}` {versions:?}, which is not a version requirement: {reason}"
            ),
        }
    }
}

impl std::error::Error for CompatError {}

/// The `[runtime.<name>]` tables: settings that only one runtime reads. Only whose they are
/// is kept.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "BTreeMap<String, BTreeMap<String, IgnoredAny>>")]
pub struct RuntimeTables {
    /// Names of the runtimes that have one.
    pub names: BTreeSet<String>,
}

impl TryFrom<BTreeMap<String, BTreeMap<String, IgnoredAny>>> for RuntimeTables {
    type Error = String;

    fn try_from(
        tables: BTreeMap<String, BTreeMap<String, IgnoredAny>>,
    ) -> Result<Self, Self::Error> {
        check_names(tables.keys())?;
        Ok(Self {
            names: tables.into_keys().collect(),
        })
    }
}

/// Whether `name` can be that of a runtime: ASCII letters, digits, `_` and `-`, which a TOML key
/// can have without quotes.
pub fn is_valid_runtime_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn check_names<'a>(names: impl IntoIterator<Item = &'a String>) -> Result<(), String> {
    match names.into_iter().find(|name| !is_valid_runtime_name(name)) {
        Some(name) => Err(format!(
            "the name of a runtime, {name:?}, must only contain ASCII letters, digits, `_` and `-`"
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_one_runtime_is_enough() {
        let parse = |toml: &str| toml::from_str::<Compat>(toml);
        let requirement = VersionReq::parse("0.3").unwrap();

        assert_eq!(parse("").unwrap().versions_of("engine"), Ok(None));
        let one = parse("engine = \"0.3\"").unwrap();
        assert_eq!(one.versions_of("engine"), Ok(Some(requirement.clone())));
        assert_eq!(
            Compat::with("engine", &requirement).versions_of("engine"),
            Ok(Some(requirement.clone()))
        );
        // Versions of others are not read.
        let both = parse("other = \"stone age\"\nengine = \"0.3\"").unwrap();
        assert_eq!(both.versions_of("engine"), Ok(Some(requirement)));
        assert_eq!(both.runtimes().collect::<Vec<_>>(), ["engine", "other"]);
        assert_eq!(
            both.versions_of("other").unwrap_err().to_string(),
            "works with `other` \"stone age\", which is not a version requirement: unexpected \
             character 's' while parsing major version number"
        );
        let others = parse("b = \"1\"\na-2 = \"1\"").unwrap();
        assert_eq!(
            others.versions_of("engine").unwrap_err().to_string(),
            "works with `a-2`, `b`, not with `engine`"
        );

        for (toml, expected) in [
            ("\"my runtime\" = \"1\"", "ASCII letters"),
            ("\"r\u{fc}ne\" = \"1\"", "ASCII letters"),
            ("\"\" = \"1\"", "ASCII letters"),
            ("other = 1", "expected a string"),
        ] {
            let error = parse(toml).unwrap_err().to_string();
            assert!(error.contains(expected), "{toml}: {error}");
        }
    }

    #[test]
    fn is_written_as_it_is_read() {
        let toml = "engine = \"0.3\"\nother = \"any\"\n";
        let compat: Compat = toml::from_str(toml).unwrap();
        assert_eq!(toml::to_string(&compat).unwrap(), toml);
    }

    #[test]
    fn what_is_in_runtime_tables_is_not_checked() {
        let tables: RuntimeTables =
            toml::from_str("[rune]\na = 1\n[other]\nb = [1979-05-27, { c = 1.5 }]\n").unwrap();
        assert!(tables.names.iter().eq(["other", "rune"]));
        toml::from_str::<RuntimeTables>("name = \"rune\"").unwrap_err();
        toml::from_str::<RuntimeTables>("[\"a b\"]").unwrap_err();
    }
}
