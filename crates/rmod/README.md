# rmod (`runeengine_rmod`)

The rmod package format, as
[specified in `docs/spec/rmod.md`](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md).

An rmod is a packaged mod: a WebAssembly component and its manifest. It is published to the rmod
registry and declared as a dependency in a project's manifest, where [scribe](https://github.com/runeengine/rune/tree/main/crates/scribe) resolves it.

This crate owns the package format: building and unpacking archives. The mod manifest
(`rmod.toml`, with the mod's own dependencies and the runtimes it works with) is defined in
[`rmod_manifest`](https://github.com/runeengine/rune/tree/main/crates/rmod_manifest) and re-exported here, for code that only needs to read
manifests without the packaging dependencies. Like [`rpak`](https://github.com/runeengine/rune/tree/main/crates/rpak), this crate must stay
free of server, network and UI dependencies.

It also knows no runtime: what is a runtime's own, such as its name, is given by whoever uses this
crate. For Rune, that is in [`rune_manifest`](https://github.com/runeengine/rune/tree/main/crates/rune_manifest).

## What it does

- **Packages** (`Package`) are read from mod directories and [archives](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#archives), and written
  as both. They are built deterministically, so packing the same mod twice with the same build of this
  crate gives the same bytes. Reading an archive caps how much it may expand to (`Limits`).
- **Content hashes** (`ContentHash`) [identify a mod](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#the-content-hash), whatever archive it is
  in. Lockfiles and the store record them; clients check them after unpacking.
- **Checksums** (`Checksum`) are the SHA-256 of an archive. The registry index lists them, so that clients
  can check a download before unpacking it.
- **Configs of a project's mods** (`Configs`) are put together of what the project and
  [other mods](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#what-mods-write-in-configs) write, with where each
  item is from. Two that write the same item are refused.
- **Schemas of configs and components** are checked with the feature `config`: `Package::check_schemas` says
  whether a mod has [ones that can be published](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#config-schemas), and `ConfigSchema` checks configs
  by one, and what a mod writes in the configs of those it depends on. Both are given what the keywords start with that a runtime has reserved. Reading a package does
  not check its schemas, so that runtimes need no JSON Schema. `outline` says what a config can have, for
  people, and `embed` puts a schema in a larger one.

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
- Implemented: checking the schemas of configs, putting configs together and checking them by the schemas.
- Not yet: packaging other files (such as assets).
