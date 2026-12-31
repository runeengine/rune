//! Scopes, which packages are named in (`@alice/physics`), and the names nobody can take.
//!
//! A scope is made by an account but is apart from it. Its members publish the packages in it;
//! those who are admins also choose the members. Scopes and logins share their names: a scope
//! cannot have the login of someone else's account, nor a new account the name of a scope.
//! [`AccountStore`](crate::AccountStore) keeps both, so that it can hold them to that.
//!
//! Scopes are named here without their `@`.

use crate::accounts::UserId;
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

/// Longest login or scope.
pub const MAX_NAME_LEN: usize = 39;

/// Whether `name` can be a login or a scope: 1 to 39 lowercase ASCII letters, digits and `-`,
/// not starting or ending with `-` and without `--`.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

/// Internal identifier of a [`Scope`], made with it. One made later with the same name has another,
/// so what belongs to a scope is recorded with this rather than with the name alone.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScopeId(pub String);

/// A scope and who is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub id: ScopeId,
    pub name: String,
    /// In the order they were added. At least one is an admin.
    pub members: Vec<ScopeMember>,
}

/// An account in a [`Scope`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeMember {
    pub user: UserId,
    /// `None` if the account no longer exists.
    pub login: Option<String>,
    pub role: ScopeRole,
}

/// What a member of a scope may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScopeRole {
    /// Publish and yank the packages of the scope.
    Member,
    /// That, and add and remove members.
    Admin,
}

/// What an account may do in a [`Scope`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeAccess {
    pub scope: ScopeId,
    /// The account's login. `None` if it no longer exists.
    pub login: Option<String>,
    /// `None` if it is not in the scope.
    pub role: Option<ScopeRole>,
}

impl Scope {
    /// The role of `user`, if they are in the scope.
    pub fn role(&self, user: &UserId) -> Option<ScopeRole> {
        self.members
            .iter()
            .find(|member| member.user == *user)
            .map(|member| member.role)
    }
}

/// Names that no account or scope can be made with.
///
/// Those of the package formats ([`ReservedNames::ALWAYS`]) are reserved in every registry; the
/// others are each registry's to choose, and are [`ReservedNames::DEFAULT`] unless it does.
/// Written as the latter, separated by commas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservedNames {
    chosen: BTreeSet<String>,
}

impl ReservedNames {
    /// Reserved in every registry, whatever its settings.
    pub const ALWAYS: &[&str] = &["rmod", "rmods", "rpak", "rpaks"];

    /// Reserved too, unless a registry chooses others.
    pub const DEFAULT: &[&str] = &[
        // General terms.
        "mod",
        "mods",
        // Claiming to be official.
        "official",
        "std",
        "core",
        // Claiming to run the registry.
        "admin",
        "support",
        "security",
        "staff",
        "system",
        "root",
        // Rune, whose project makes this registry, and its package manager.
        "rune",
        "runeengine",
        "rune-engine",
        "scribe",
        // What Rune is built on. Handed to those projects if they ask.
        "bevy",
        "wasvy",
        // Placeholders.
        "example",
        "test",
        "local",
    ];

    pub fn contains(&self, name: &str) -> bool {
        Self::ALWAYS.contains(&name) || self.chosen.contains(name)
    }
}

impl Default for ReservedNames {
    fn default() -> Self {
        Self {
            chosen: Self::DEFAULT.iter().map(|&name| name.into()).collect(),
        }
    }
}

impl fmt::Display for ReservedNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, name) in self.chosen.iter().enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            f.write_str(name)?;
        }
        Ok(())
    }
}

impl FromStr for ReservedNames {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let names = s.split(',').map(str::trim).filter(|name| !name.is_empty());
        let chosen = names
            .map(|name| {
                // One that cannot be taken anyway is a mistake, such as `@core`.
                if is_valid_name(name) {
                    Ok(name.to_owned())
                } else {
                    Err(format!("`{name}` cannot be a login or a scope"))
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { chosen })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_names() {
        for good in ["a", "alice", "alice-smith", "x2", &"a".repeat(39)] {
            assert!(is_valid_name(good), "{good}");
        }
        for bad in [
            "",
            "Alice",
            "al_ice",
            "-alice",
            "alice-",
            "al--ice",
            "al.ice",
            "@alice",
            "\u{e9}",
            &"a".repeat(40),
        ] {
            assert!(!is_valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn reserved_names_are_chosen_but_for_the_formats() {
        let default = ReservedNames::default();
        for name in ReservedNames::ALWAYS.iter().chain(ReservedNames::DEFAULT) {
            assert!(is_valid_name(name), "{name}");
            assert!(default.contains(name), "{name}");
        }
        assert!(!default.contains("alice"));
        assert_eq!(default.to_string().parse(), Ok(default));

        let chosen: ReservedNames = "acme, admin,".parse().unwrap();
        assert!(chosen.contains("acme") && chosen.contains("admin"));
        assert!(!chosen.contains("core"));
        assert!(!chosen.contains("rune"));
        assert!(chosen.contains("rmod"));
        let none: ReservedNames = "".parse().unwrap();
        assert!(!none.contains("admin"));
        assert!(none.contains("rpaks"));
        assert!("@core".parse::<ReservedNames>().is_err());
    }
}
