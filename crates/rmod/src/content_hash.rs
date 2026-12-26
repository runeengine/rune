//! Content hashes: what identifies a mod, whatever archive carries it.

use crate::Checksum;
use crate::checksum::ParseChecksumError;
use std::fmt;
use std::str::FromStr;

/// SHA-256 of a mod's files, which identifies the mod in lockfiles and the store.
///
/// Unlike an archive's [`Checksum`], it does not depend on how the files are archived or
/// compressed: the same `rmod.toml` and entry give the same hash, so the archive format can
/// change and copies of a mod from different registries are recognized as the same.
///
/// It is the SHA-256 of one line per file, sorted by path, each holding the file's SHA-256
/// in lowercase hexadecimal, two spaces, its path inside the mod directory (components
/// joined with `/`) and a line feed. This is the output of `sha256sum` sorted by path, so in
/// a mod directory whose entry is `ui.wasm`:
///
/// ```sh
/// sha256sum rmod.toml ui.wasm | sort -k 2 | sha256sum
/// ```
///
/// (Where `sha256sum` marks files with ` *` rather than two spaces, as on Windows, the
/// listing differs; the lines must be `<hex>  <path>`.)
///
/// Displayed and parsed as 64 lowercase hexadecimal digits.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContentHash(Checksum);

impl ContentHash {
    /// Hash of the files `(path, contents)`, in any order. Paths must be distinct and hold
    /// no line feed.
    pub fn of_files<'a>(files: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> Self {
        let mut lines: Vec<(&str, Checksum)> = files
            .into_iter()
            .map(|(path, data)| {
                debug_assert!(!path.contains('\n'), "path {path:?} holds a line feed");
                (path, Checksum::of(data))
            })
            .collect();
        lines.sort_by(|a, b| a.0.cmp(b.0));
        let listing: String = lines
            .iter()
            .map(|(path, checksum)| format!("{checksum}  {path}\n"))
            .collect();
        Self(Checksum::of(listing.as_bytes()))
    }

    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Checksum::from_bytes(bytes))
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ContentHash({self})")
    }
}

impl FromStr for ContentHash {
    type Err = ParseChecksumError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.parse().map(Self)
    }
}

/// Serialized as its hexadecimal string.
impl serde::Serialize for ContentHash {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for ContentHash {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Checksum::deserialize(deserializer).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_sorted_sha256sum_listing() {
        // printf a > rmod.toml; printf b > ui.wasm
        // sha256sum rmod.toml ui.wasm | sort -k 2 | sha256sum
        let hash = ContentHash::of_files([("ui.wasm", &b"b"[..]), ("rmod.toml", &b"a"[..])]);
        assert_eq!(
            hash.to_string(),
            "c92fb4365ebe7ea441ad1b32313be25d01625b1f928a9969f7c9788a9ec0ad8e"
        );
        assert_eq!(hash.to_string().parse::<ContentHash>(), Ok(hash));
    }

    #[test]
    fn depends_on_paths_and_contents() {
        let base = ContentHash::of_files([("rmod.toml", &b"a"[..]), ("ui.wasm", &b"b"[..])]);
        for other in [
            ContentHash::of_files([("rmod.toml", &b"a"[..]), ("ui.wasm", &b"c"[..])]),
            ContentHash::of_files([("rmod.toml", &b"a"[..]), ("bin/ui.wasm", &b"b"[..])]),
            ContentHash::of_files([("rmod.toml", &b"b"[..]), ("ui.wasm", &b"a"[..])]),
        ] {
            assert_ne!(base, other);
        }
    }
}
