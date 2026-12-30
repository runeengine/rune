//! The tables that name runtimes, which `rmod.toml` and `rune.toml` share: `[compat]` and
//! `[runtime.<name>]` (see `docs/design/rpak-format.md`).

use semver::VersionReq;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// What Rune is called among runtimes.
const RUNE: &str = "rune";

/// The `[compat]` table: the runtimes something works with, any one of which is enough, and the
/// versions of each that will do. Without any, it works with every version of every runtime.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    try_from = "BTreeMap<String, String>",
    into = "BTreeMap<String, String>"
)]
pub struct Compat {
    rune: Option<VersionReq>,
    /// Runtimes other than Rune. How they write versions is their own matter.
    others: BTreeMap<String, String>,
}

impl Compat {
    /// The Rune versions it works with: `None` for any.
    pub fn rune(&self) -> Result<Option<&VersionReq>, NotForRune> {
        if self.rune.is_none() && !self.others.is_empty() {
            return Err(NotForRune {
                runtimes: self.others.keys().cloned().collect(),
            });
        }
        Ok(self.rune.as_ref())
    }

    /// Names of the runtimes other than Rune it works with.
    pub fn others(&self) -> impl Iterator<Item = &str> {
        self.others.keys().map(String::as_str)
    }

    /// Whether it names no runtime, and so works with any.
    pub fn is_empty(&self) -> bool {
        self.rune.is_none() && self.others.is_empty()
    }
}

/// For Rune alone, at these versions.
impl From<VersionReq> for Compat {
    fn from(rune: VersionReq) -> Self {
        Self {
            rune: Some(rune),
            others: BTreeMap::new(),
        }
    }
}

impl TryFrom<BTreeMap<String, String>> for Compat {
    type Error = String;

    fn try_from(mut runtimes: BTreeMap<String, String>) -> Result<Self, Self::Error> {
        check_names(runtimes.keys())?;
        let rune = runtimes
            .remove(RUNE)
            .map(|versions| {
                VersionReq::parse(&versions).map_err(|e| {
                    format!("`{versions}`, for `{RUNE}`, is not a version requirement: {e}")
                })
            })
            .transpose()?;
        Ok(Self {
            rune,
            others: runtimes,
        })
    }
}

impl From<Compat> for BTreeMap<String, String> {
    fn from(compat: Compat) -> Self {
        let mut runtimes = compat.others;
        if let Some(rune) = compat.rune {
            runtimes.insert(RUNE.to_owned(), rune.to_string());
        }
        runtimes
    }
}

/// Something works with other runtimes, but not with Rune.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotForRune {
    /// Names of the runtimes it works with.
    pub runtimes: Vec<String>,
}

impl fmt::Display for NotForRune {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "works with `{}`, not with Rune",
            self.runtimes.join("`, `")
        )
    }
}

impl std::error::Error for NotForRune {}

/// The `[runtime.<name>]` tables: settings that only one runtime reads. Rune has none yet, so only
/// whose they are is kept.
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

        assert_eq!(parse("").unwrap().rune(), Ok(None));
        assert_eq!(
            parse("rune = \"0.3\"").unwrap().rune(),
            Ok(Some(&requirement))
        );
        // Versions of others are not read.
        let both = parse("other = \"stone age\"\nrune = \"0.3\"").unwrap();
        assert_eq!(both.rune(), Ok(Some(&requirement)));
        assert_eq!(both.others().collect::<Vec<_>>(), ["other"]);
        let others = parse("b = \"1\"\na-2 = \"1\"").unwrap();
        assert_eq!(
            others.rune().unwrap_err().to_string(),
            "works with `a-2`, `b`, not with Rune"
        );

        for (toml, expected) in [
            ("rune = \"new\"", "`new`, for `rune`"),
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
        let toml = "other = \"any\"\nrune = \"^0.3\"\n";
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
