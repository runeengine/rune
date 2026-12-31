//! API tokens: generating them, storing only their hash, and what each one allows.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

/// One of the registries that share this crate. They may also share accounts (see
/// `docs/design/shared-accounts.md`), so a [`Grant`] says which of them a token is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistryKind {
    /// Of mods.
    Rmod,
    /// Of rpaks.
    Rpak,
}

impl RegistryKind {
    pub const ALL: [Self; 2] = [Self::Rmod, Self::Rpak];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Rmod => "rmod",
            Self::Rpak => "rpak",
        }
    }
}

impl fmt::Display for RegistryKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for RegistryKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut kinds = Self::ALL.into_iter();
        kinds
            .find(|kind| kind.name() == s)
            .ok_or_else(|| format!("`{s}` is not a registry"))
    }
}

/// Random bytes in a token.
const TOKEN_BYTES: usize = 32;

/// An API token in clear, as given to its user once and sent by clients.
///
/// It starts with the name of the registry it is for, as in `rmod_` and 64 hexadecimal digits, so
/// that leaked tokens are easy to recognize, for example by secret scanners. `rmod_rpak_` is kept
/// for tokens that are for both, which cannot be made yet.
///
/// The registry never stores it: it keeps its [`TokenHash`] and looks tokens up by hash.
/// `Debug` does not show the secret.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenSecret(String);

impl TokenSecret {
    /// A new random token for `registry`.
    pub fn generate(registry: RegistryKind) -> Self {
        Self(format!("{registry}_{}", random_secret()))
    }

    /// Parses a token sent by a client. Returns `None` for anything that cannot be a token,
    /// so that it is rejected without a lookup.
    pub fn parse(s: &str) -> Option<Self> {
        let (registry, digits) = s.split_once('_')?;
        registry.parse::<RegistryKind>().ok()?;
        let well_formed = digits.len() == TOKEN_BYTES * 2
            && digits
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        well_formed.then(|| Self(s.to_owned()))
    }

    /// Parses the value of an `Authorization: Bearer <token>` header.
    pub fn from_authorization(header: &str) -> Option<Self> {
        let (scheme, token) = header.trim().split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("bearer") {
            return None;
        }
        Self::parse(token.trim())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The registry it says it is for. What it is good for is in its [`Grant`].
    pub fn registry(&self) -> RegistryKind {
        let (registry, _) = self.0.split_once('_').expect("a token has a prefix");
        registry.parse().expect("the prefix is a registry")
    }

    pub fn hash(&self) -> TokenHash {
        TokenHash(Sha256::digest(self.0.as_bytes()).into())
    }
}

impl fmt::Debug for TokenSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenSecret(..)")
    }
}

/// A random secret of 64 hexadecimal digits, for secrets other than API tokens (sessions,
/// sign-in state). Store its [`TokenHash::of`], never the secret.
pub fn random_secret() -> String {
    let mut bytes = [0; TOKEN_BYTES];
    getrandom::fill(&mut bytes).expect("the system random number generator is available");
    hex(&bytes)
}

/// SHA-256 of a [`TokenSecret`], which is what the registry stores.
///
/// Tokens are long random strings, so a fast unsalted hash is enough: it cannot be reversed
/// by guessing, unlike a hash of a password. Serialized as 64 hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TokenHash([u8; 32]);

impl TokenHash {
    /// SHA-256 of `secret`, for secrets other than API tokens such as session cookies.
    pub fn of(secret: &str) -> Self {
        Self(Sha256::digest(secret.as_bytes()).into())
    }

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Display for TokenHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&hex(&self.0))
    }
}

impl fmt::Debug for TokenHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TokenHash({self})")
    }
}

impl FromStr for TokenHash {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let error = || format!("`{s}` is not 64 hexadecimal digits");
        if s.len() != 64 {
            return Err(error());
        }
        let digit = |d: u8| char::from(d).to_digit(16).ok_or_else(error);
        let mut bytes = [0; 32];
        for (byte, &[high, low]) in bytes.iter_mut().zip(s.as_bytes().as_chunks::<2>().0) {
            *byte = (digit(high)? << 4 | digit(low)?) as u8;
        }
        Ok(Self(bytes))
    }
}

impl Serialize for TokenHash {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for TokenHash {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Something a token may be allowed to do. Reading needs no token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Publish the first version of a package, creating it.
    PublishNew,
    /// Publish a new version of a package in a scope the user is in.
    PublishUpdate,
    /// Yank and unyank versions.
    Yank,
    /// Create scopes, and add and remove the members of those the user is an admin of.
    ManageScopes,
}

/// What a token allows: some permissions in one registry, on every package its user may change or
/// only on some.
///
/// Whether its user may is checked separately: a grant never allows acting on a scope the user
/// is not in, nor on its packages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    /// The registry the token is for: any other refuses it, even one with the same accounts.
    ///
    /// Scopes belong to the accounts, so where these are shared, changing the members of one
    /// changes who may publish in the other registry too.
    pub registry: RegistryKind,
    pub permissions: BTreeSet<Permission>,
    /// Packages the token is limited to, or `None` for all. One that is limited cannot manage
    /// scopes, which are not packages.
    pub packages: Option<BTreeSet<String>>,
}

impl Grant {
    /// Every permission on every package of `registry`.
    pub fn full(registry: RegistryKind) -> Self {
        Self {
            registry,
            permissions: [
                Permission::PublishNew,
                Permission::PublishUpdate,
                Permission::Yank,
                Permission::ManageScopes,
            ]
            .into(),
            packages: None,
        }
    }

    pub fn allows(&self, permission: Permission, package: &str) -> bool {
        self.permissions.contains(&permission)
            && self
                .packages
                .as_ref()
                .is_none_or(|packages| packages.contains(package))
    }

    /// Whether the token may create scopes and change their members.
    pub fn allows_managing_scopes(&self) -> bool {
        self.permissions.contains(&Permission::ManageScopes) && self.packages.is_none()
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tokens_parse_and_differ() {
        let a = TokenSecret::generate(RegistryKind::Rmod);
        let b = TokenSecret::generate(RegistryKind::Rmod);
        assert_ne!(a, b);
        assert_ne!(a.hash(), b.hash());
        assert_eq!(TokenSecret::parse(a.as_str()), Some(a.clone()));
        let header = format!("Bearer {}", a.as_str());
        assert_eq!(TokenSecret::from_authorization(&header), Some(a));
        assert!(!format!("{:?}", b).contains(b.as_str().strip_prefix("rmod_").unwrap()));

        for registry in RegistryKind::ALL {
            assert_eq!(TokenSecret::generate(registry).registry(), registry);
        }
    }

    #[test]
    fn rejects_malformed_tokens() {
        let valid = TokenSecret::generate(RegistryKind::Rmod);
        let digits = valid.as_str().strip_prefix("rmod_").unwrap();
        for s in [
            "",
            digits,
            &format!("other_{digits}"),
            &format!("rmod_rpak_{digits}"),
            &format!("rmod_{}", &digits[1..]),
            &format!("rmod_{}", digits.to_uppercase()),
        ] {
            assert_eq!(TokenSecret::parse(s), None, "{s:?}");
        }
        let basic = format!("Basic {}", valid.as_str());
        assert_eq!(TokenSecret::from_authorization(&basic), None);
    }

    #[test]
    fn hash_round_trips_as_hex() {
        let hash = TokenSecret::generate(RegistryKind::Rpak).hash();
        assert_eq!(hash.to_string().parse::<TokenHash>(), Ok(hash));
    }

    #[test]
    fn grants() {
        let full = Grant::full(RegistryKind::Rmod);
        assert!(full.allows(Permission::Yank, "anything"));
        assert!(full.allows_managing_scopes());

        let limited = Grant {
            registry: RegistryKind::Rmod,
            permissions: [Permission::PublishUpdate].into(),
            packages: Some(["ui".to_owned()].into()),
        };
        assert!(limited.allows(Permission::PublishUpdate, "ui"));
        assert!(!limited.allows(Permission::PublishUpdate, "physics"));
        assert!(!limited.allows(Permission::Yank, "ui"));
        assert!(!limited.allows_managing_scopes());
        let limited = Grant {
            packages: limited.packages,
            ..Grant::full(RegistryKind::Rmod)
        };
        assert!(!limited.allows_managing_scopes());
    }
}
