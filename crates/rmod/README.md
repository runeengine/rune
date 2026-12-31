# rmod (`runeengine_rmod`)

The rmod package format.

An rmod is a packaged mod for a runtime, such as Rune. It is published to the rmod registry and
declared as a dependency in a project's manifest (`rune.toml` for Rune), where [scribe](https://github.com/runeengine/rune/tree/main/crates/scribe) resolves it.

This crate owns the package format: building and unpacking archives. The mod manifest
(`rmod.toml`, with the mod's own dependencies and the runtimes it works with) is defined in
[`rmod_manifest`](https://github.com/runeengine/rune/tree/main/crates/rmod_manifest) and re-exported here, for code that only needs to read
manifests without the packaging dependencies. Like [`rpak`](https://github.com/runeengine/rune/tree/main/crates/rpak), this crate must stay
free of server, network and UI dependencies.

It also knows no runtime: what is a runtime's own, such as its name, is given by whoever uses this
crate. For Rune, that is in [`rune_manifest`](https://github.com/runeengine/rune/tree/main/crates/rune_manifest).

## Archives

An rmod archive (`<name>-<version>.rmod`) is a gzip-compressed tar holding exactly these regular
files, at the paths they have in a mod directory: `rmod.toml`, the entry component it names and, if
the mod takes a config, the [schema](#config-schemas) it names. Other files in a mod directory are not packaged. A version that `rmod.toml` takes from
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
- Reading an archive accepts only `rmod.toml` and the files it names, as regular files with relative
  paths, and caps how much it may expand to (`Limits`), since archives come from anyone.

### Content hash

The content hash is the SHA-256 of one line per file (`rmod.toml` and those it names), sorted by
path, each `<sha256 of the file>  <path>` (two spaces, components joined with `/`) ending in a
line feed: the output of `sha256sum` sorted by path. In the directory of a mod without a config
whose entry is `ui.wasm`:

```sh
sha256sum rmod.toml ui.wasm | sort -k 2 | sha256sum
```

(Where `sha256sum` writes ` *` instead of two spaces, as on Windows, the lines differ.) Paths
cannot hold control characters, so every listing is unambiguous.

### Config schemas

A mod that takes a config names a JSON Schema of it in `[config]` of `rmod.toml` (see
[`docs/design/mod-config.md`](https://github.com/runeengine/rune/blob/main/docs/design/mod-config.md)). Published versions are
never replaced, so scribe and the registry only publish a mod if its schema

- is JSON of at most 256 KiB, nested at most 64 levels deep;
- is valid JSON Schema of draft 2020-12, and says so at the top:
  `"$schema": "https://json-schema.org/draft/2020-12/schema"`;
- has `"type": "object"` at the top;
- refers only to itself (`"$ref": "#/$defs/..."`), to something that is there, and has `$id` at most
  at the top. Nothing is ever fetched;
- has at most 256 patterns, which are regular expressions without look-around or backreferences, so
  that checking a text takes time linear in its length;
- has no keyword of older drafts (`definitions`, `dependencies`), and none that a
  runtime has reserved. Which those are is given to the check, as what they start with: `x-rune-` for
  Rune. A runtime that adds keywords calls them `x-<its name>-...`, and those of others are not looked
  at.

`Package::check_config_schema` checks this, with the feature `config`, which also has `ConfigSchema` to
check configs by a schema. Reading a package does not, so
that runtimes need no JSON Schema.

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
- Implemented: checking the schemas of configs, and configs by them. Nothing gives a mod its config yet.
- Not yet: packaging other files (such as assets).
