//! Names of mods, and how manifests write which mod they mean.

use semver::VersionReq;
use std::fmt;
use std::str::FromStr;

/// Longest scope, without its `@`.
const MAX_SCOPE_LEN: usize = 39;

/// Whether `name` can be used as a mod name: a [bare name](is_valid_bare_name), such as
/// `physics`, or one in a [scope](is_valid_scope), such as `@alice/physics`.
///
/// As a path, a valid name stays inside the directory it is joined to: one directory for a bare
/// name, and two for a name in a scope.
pub fn is_valid_name(name: &str) -> bool {
    match split_scope(name) {
        (Some(scope), bare) => is_valid_scope(scope) && is_valid_bare_name(bare),
        (None, bare) => is_valid_bare_name(bare),
    }
}

/// Whether `name` can be a mod name without a scope, or the alias a manifest gives a mod:
/// non-empty and made only of lowercase ASCII letters, digits, `_` and `-`, so that it is also a
/// safe directory name.
pub fn is_valid_bare_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// Whether `scope`, without its `@`, can be a scope: 1 to 39 lowercase ASCII letters, digits and
/// `-`, not starting or ending with `-` and without `--`. Logins of registries have the same rule.
pub fn is_valid_scope(scope: &str) -> bool {
    !scope.is_empty()
        && scope.len() <= MAX_SCOPE_LEN
        && scope
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !scope.starts_with('-')
        && !scope.ends_with('-')
        && !scope.contains("--")
}

/// The scope of `name`, without its `@`, and the rest: `alice` and `physics` for
/// `@alice/physics`. A name that is not in a scope is returned whole. Neither part is checked.
pub fn split_scope(name: &str) -> (Option<&str>, &str) {
    match name
        .strip_prefix('@')
        .and_then(|scoped| scoped.split_once('/'))
    {
        Some((scope, bare)) => (Some(scope), bare),
        None => (None, name),
    }
}

/// A mod in a scope and the versions of it that will do, written `@alice/physics@1.2`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedRequirement {
    /// The mod's name, with its scope: `@alice/physics`.
    pub name: String,
    pub version: VersionReq,
}

impl fmt::Display for ScopedRequirement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.name, self.version)
    }
}

impl FromStr for ScopedRequirement {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let scoped = s
            .strip_prefix('@')
            .ok_or_else(|| format!("`{s}` is not written `@scope/name@version`"))?;
        // The `@` after the one the scope starts with.
        let (name, version) = match scoped.split_once('@') {
            Some((name, version)) => (&s[..=name.len()], version.trim()),
            None => (s, ""),
        };
        if split_scope(name).0.is_none() || !is_valid_name(name) {
            return Err(format!(
                "`{name}` is not the name of a mod in a scope, such as `@alice/physics`"
            ));
        }
        if version.is_empty() {
            return Err(format!(
                "`{s}` does not say which versions will do, such as `{name}@1.2`"
            ));
        }
        let version = VersionReq::parse(version)
            .map_err(|e| format!("`{version}`, for `{name}`, is not a version requirement: {e}"))?;
        Ok(Self {
            name: name.to_owned(),
            version,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_bare_or_in_a_scope() {
        let long = format!("@{}/ui", "a".repeat(39));
        for name in ["ui", "my_mod-2", "@alice/ui", "@a-1/my_mod", long.as_str()] {
            assert!(is_valid_name(name), "{name}");
        }
        let too_long = format!("@{}/ui", "a".repeat(40));
        for name in [
            "",
            "UI",
            "a/b",
            "@alice",
            "@alice/",
            "@/ui",
            "@alice/a/b",
            "@alice/../ui",
            "@../ui",
            "@al_ice/ui",
            "@-a/ui",
            "@a-/ui",
            "@a--b/ui",
            "@alice/UI",
            "@alice\\ui",
            too_long.as_str(),
        ] {
            assert!(!is_valid_name(name), "{name}");
        }
    }

    #[test]
    fn requirements_name_a_mod_and_its_versions() {
        let parse = |s: &str| s.parse::<ScopedRequirement>();
        let physics = parse("@alice/physics@1.2").unwrap();
        assert_eq!(physics.name, "@alice/physics");
        assert_eq!(physics.version, VersionReq::parse("1.2").unwrap());
        assert_eq!(parse(&physics.to_string()).unwrap(), physics);

        let range = parse("@bob/physics@>=1.2, <2").unwrap();
        assert_eq!(range.name, "@bob/physics");
        assert_eq!(range.version, VersionReq::parse(">=1.2, <2").unwrap());
    }

    #[test]
    fn requirements_say_what_is_wrong() {
        for (s, expected) in [
            ("1.2", "`@scope/name@version`"),
            ("@alice/physics", "`@alice/physics@1.2`"),
            ("@alice/physics@", "which versions"),
            ("@alice/physics@new", "not a version requirement"),
            ("@alice@1.2", "in a scope"),
            ("@Alice/physics@1.2", "in a scope"),
            ("@alice/../x@1.2", "in a scope"),
        ] {
            let error = s.parse::<ScopedRequirement>().unwrap_err();
            assert!(error.contains(expected), "{s}: {error}");
        }
    }
}
