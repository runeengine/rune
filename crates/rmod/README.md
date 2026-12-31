# rmod (`runeengine_rmod`)

The rmod package format.

An rmod is a packaged mod: a WebAssembly component and its manifest. It is published to the rmod
registry and declared as a dependency in a project's manifest, where [scribe](https://github.com/runeengine/rune/tree/main/crates/scribe) resolves it.

This crate owns the package format: building and unpacking archives. The mod manifest
(`rmod.toml`, with the mod's own dependencies and the runtimes it works with) is defined in
[`rmod_manifest`](https://github.com/runeengine/rune/tree/main/crates/rmod_manifest) and re-exported here, for code that only needs to read
manifests without the packaging dependencies. Like [`rpak`](https://github.com/runeengine/rune/tree/main/crates/rpak), this crate must stay
free of server, network and UI dependencies.

## Archives

An rmod archive (`<name>-<version>.rmod`) is a gzip-compressed tar holding exactly two
regular files, at the paths they have in a mod directory: `rmod.toml` and the entry component
it names. Other files in a mod directory are not packaged. A version that `rmod.toml` takes from
one of them (`version = { from = "Cargo.toml" }`) is replaced by the version itself.

- Archives are built deterministically (sorted entries, no timestamps, owners or OS marker),
  so packing the same mod twice with the same build of this crate gives the same bytes.
  Another compressor may give other bytes for the same files.
- A mod is identified by its content hash (`ContentHash`): the SHA-256 of its files, not of
  an archive, so it stays the same if archives are built otherwise or the archive format
  changes, and copies from different registries are recognized as the same mod. Lockfiles
  and the store record it; clients check it after unpacking.
- An archive's own SHA-256 (`Checksum`) is listed by the registry index so that clients can
  check a download before unpacking it.
- Both are 64 lowercase hex digits.
- Reading an archive accepts only `rmod.toml` and its entry, as regular files with relative
  paths, and caps how much it may expand to (`Limits`), since archives come from anyone.

### Content hash

The content hash is the SHA-256 of one line per file (`rmod.toml` and the entry), sorted by
path, each `<sha256 of the file>  <path>` (two spaces, components joined with `/`) ending in a
line feed: the output of `sha256sum` sorted by path. In a mod directory whose entry is
`ui.wasm`:

```sh
sha256sum rmod.toml ui.wasm | sort -k 2 | sha256sum
```

(Where `sha256sum` writes ` *` instead of two spaces, as on Windows, the lines differ.) Entry
paths cannot hold control characters, so every listing is unambiguous.

```rust
use rmod::{Checksum, Limits, Package};

let package = Package::from_mod_dir("mods/physics")?;
let hash = package.content_hash();
let archive = package.to_archive();
let checksum = Checksum::of(&archive);

let package = Package::from_archive(&archive, Limits::default())?;
assert_eq!(package.content_hash(), hash);
package.unpack("store/physics/1.2.0")?;
```

## Status

- Implemented: reading packages from mod directories and archives, writing both, archive
  checksums and content hashes.
- Not yet: packaging files other than the entry (such as assets).
