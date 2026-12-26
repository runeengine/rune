//! API tokens: generating them, storing only their hash, and what each one allows.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

/// Prefix of every API token, so that leaked tokens are easy to recognize (for example by
/// secret scanners).
pub const TOKEN_PREFIX: &str = "rune_";

/// Random bytes in a token.
const TOKEN_BYTES: usize = 32;

/// An API token in clear, as given to its user once and sent by clients.
///
/// The registry never stores it: it keeps its [`TokenHash`] and looks tokens up by hash.
/// `Debug` does not show the secret.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenSecret(String);

impl TokenSecret {
    /// A new random token.
    pub fn generate() -> Self {
        let mut bytes = [0; TOKEN_BYTES];
        getrandom::fill(&mut bytes).expect("the system random number generator is available");
        Self(format!("{TOKEN_PREFIX}{}", hex(&bytes)))
    }

    /// Parses a token sent by a client. Returns `None` for anything that cannot be a token,
    /// so that it is rejected without a lookup.
    pub fn parse(s: &str) -> Option<Self> {
        let digits = s.strip_prefix(TOKEN_PREFIX)?;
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
pub enum Scope {
    /// Publish the first version of a package, creating it.
    PublishNew,
    /// Publish a new version of a package the user owns.
    PublishUpdate,
    /// Yank and unyank versions.
    Yank,
    /// Add and remove owners.
    ChangeOwners,
}

/// What a token allows: some scopes, on every package its user owns or only on some.
///
/// Ownership is checked separately: a grant never allows acting on a package the user does
/// not own (except creating it, with [`Scope::PublishNew`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub scopes: BTreeSet<Scope>,
    /// Packages the token is limited to, or `None` for all.
    pub packages: Option<BTreeSet<String>>,
}

impl Grant {
    /// Every scope on every package.
    pub fn full() -> Self {
        Self {
            scopes: [
                Scope::PublishNew,
                Scope::PublishUpdate,
                Scope::Yank,
                Scope::ChangeOwners,
            ]
            .into(),
            packages: None,
        }
    }

    pub fn allows(&self, scope: Scope, package: &str) -> bool {
        self.scopes.contains(&scope)
            && self
                .packages
                .as_ref()
                .is_none_or(|packages| packages.contains(package))
    }
}

fn hex(bytes: &[u8]) -> String {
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
        let a = TokenSecret::generate();
        let b = TokenSecret::generate();
        assert_ne!(a, b);
        assert_ne!(a.hash(), b.hash());
        assert_eq!(TokenSecret::parse(a.as_str()), Some(a.clone()));
        let header = format!("Bearer {}", a.as_str());
        assert_eq!(TokenSecret::from_authorization(&header), Some(a));
        assert!(!format!("{:?}", b).contains(&b.as_str()[TOKEN_PREFIX.len()..]));
    }

    #[test]
    fn rejects_malformed_tokens() {
        let valid = TokenSecret::generate();
        let digits = &valid.as_str()[TOKEN_PREFIX.len()..];
        for s in [
            "",
            digits,
            &format!("other_{digits}"),
            &format!("{TOKEN_PREFIX}{}", &digits[1..]),
            &format!("{TOKEN_PREFIX}{}", digits.to_uppercase()),
        ] {
            assert_eq!(TokenSecret::parse(s), None, "{s:?}");
        }
        let basic = format!("Basic {}", valid.as_str());
        assert_eq!(TokenSecret::from_authorization(&basic), None);
    }

    #[test]
    fn hash_round_trips_as_hex() {
        let hash = TokenSecret::generate().hash();
        assert_eq!(hash.to_string().parse::<TokenHash>(), Ok(hash));
    }

    #[test]
    fn grants() {
        let full = Grant::full();
        assert!(full.allows(Scope::Yank, "anything"));

        let limited = Grant {
            scopes: [Scope::PublishUpdate].into(),
            packages: Some(["ui".to_owned()].into()),
        };
        assert!(limited.allows(Scope::PublishUpdate, "ui"));
        assert!(!limited.allows(Scope::PublishUpdate, "physics"));
        assert!(!limited.allows(Scope::Yank, "ui"));
    }
}
