//! The tables that name runtimes, which the manifests of mods and of projects share: `[compat]` and
//! `[runtime.<name>]` (see `docs/spec/rmod.md`).

use semver::VersionReq;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// The `[compat]` table: the runtimes something works with, any one of which is enough, and the
/// versions of each that will do. Without any, it works with every version of every runtime.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    try_from = "BTreeMap<String, String>",
    into = "BTreeMap<String, String>"
)]
pub struct Compat {
    runtimes: BTreeMap<String, VersionReq>,
}

impl Compat {
    /// The versions of `runtime` it works with: `None` for any. Fails if it is only for other
    /// runtimes.
    pub fn versions(&self, runtime: &str) -> Result<Option<&VersionReq>, NotForRuntime> {
        match self.runtimes.get(runtime) {
            Some(versions) => Ok(Some(versions)),
            None if self.is_empty() => Ok(None),
            None => Err(NotForRuntime {
                runtime: runtime.to_owned(),
                works_with: self.runtimes.keys().cloned().collect(),
            }),
        }
    }

    /// The runtimes it names, and the versions of each that will do.
    pub fn runtimes(&self) -> impl Iterator<Item = (&str, &VersionReq)> {
        self.runtimes
            .iter()
            .map(|(name, versions)| (name.as_str(), versions))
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
        let runtimes = runtimes
            .into_iter()
            .map(|(name, versions)| match VersionReq::parse(&versions) {
                Ok(versions) => Ok((name, versions)),
                Err(e) => Err(format!(
                    "`{versions}`, for `{name}`, is not a version requirement: {e}"
                )),
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { runtimes })
    }
}

impl From<Compat> for BTreeMap<String, String> {
    fn from(compat: Compat) -> Self {
        compat
            .runtimes
            .into_iter()
            .map(|(name, versions)| (name, versions.to_string()))
            .collect()
    }
}

/// Something works with other runtimes, but not with the one asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotForRuntime {
    /// Name of the runtime asked for.
    pub runtime: String,
    /// Names of the runtimes it works with.
    pub works_with: Vec<String>,
}

impl fmt::Display for NotForRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "works with `{}`, not with `{}`",
            self.works_with.join("`, `"),
            self.runtime
        )
    }
}

impl std::error::Error for NotForRuntime {}

/// The `[runtime.<name>]` tables: settings that only one runtime reads. What is in them is kept as it is, for
/// that runtime to read and check its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(try_from = "BTreeMap<String, Map<String, Value>>")]
pub struct RuntimeTables {
    /// By the names of the runtimes.
    tables: BTreeMap<String, Map<String, Value>>,
}

impl RuntimeTables {
    /// The table of `runtime`, if there is one.
    pub fn get(&self, runtime: &str) -> Option<&Map<String, Value>> {
        self.tables.get(runtime)
    }
}

impl TryFrom<BTreeMap<String, Map<String, Value>>> for RuntimeTables {
    type Error = String;

    fn try_from(tables: BTreeMap<String, Map<String, Value>>) -> Result<Self, Self::Error> {
        check_names(tables.keys())?;
        Ok(Self { tables })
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
        let requirement = |s: &str| VersionReq::parse(s).unwrap();

        assert_eq!(parse("").unwrap().versions("a"), Ok(None));
        let both = parse("b-2 = \">=0.2, <0.5\"\na = \"0.3\"").unwrap();
        assert_eq!(both.versions("a"), Ok(Some(&requirement("0.3"))));
        assert_eq!(both.versions("b-2"), Ok(Some(&requirement(">=0.2, <0.5"))));
        assert_eq!(
            both.runtimes().map(|(name, _)| name).collect::<Vec<_>>(),
            ["a", "b-2"]
        );
        assert_eq!(
            both.versions("c").unwrap_err().to_string(),
            "works with `a`, `b-2`, not with `c`"
        );
        let any = parse("a = \"*\"").unwrap();
        assert_eq!(any.versions("a"), Ok(Some(&VersionReq::STAR)));
        any.versions("b").unwrap_err();
    }

    #[test]
    fn every_name_and_requirement_is_checked() {
        for (toml, expected) in [
            ("a = \"1\"\nb = \"new\"", "`new`, for `b`"),
            ("a = \"0.2 || 0.3\"", "`0.2 || 0.3`, for `a`"),
            ("a = \"\"", "``, for `a`"),
            ("\"my runtime\" = \"1\"", "ASCII letters"),
            ("\"r\u{fc}ntime\" = \"1\"", "ASCII letters"),
            ("\"\" = \"1\"", "ASCII letters"),
            ("a = 1", "expected a string"),
        ] {
            let error = toml::from_str::<Compat>(toml).unwrap_err().to_string();
            assert!(error.contains(expected), "{toml}: {error}");
        }
    }

    #[test]
    fn is_written_as_it_is_read() {
        let toml = "a = \"^0.3\"\nb = \"*\"\n";
        let compat: Compat = toml::from_str(toml).unwrap();
        assert_eq!(toml::to_string(&compat).unwrap(), toml);
    }

    #[test]
    fn what_is_in_runtime_tables_is_not_checked() {
        let tables: RuntimeTables =
            toml::from_str("[some]\na = 1\n[other]\nb = [1979-05-27, { c = nan }]\n").unwrap();
        assert_eq!(tables.get("some").unwrap()["a"], 1);
        assert!(tables.get("other").is_some() && tables.get("none").is_none());
        toml::from_str::<RuntimeTables>("name = \"some\"").unwrap_err();
        toml::from_str::<RuntimeTables>("[\"a b\"]").unwrap_err();
    }
}
