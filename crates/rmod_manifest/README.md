# rmod_manifest (`runeengine_rmod_manifest`)

Data model and parser for `rmod.toml`, the manifest of a mod.

The manifest is read by everything that looks at a mod: the runtimes that load it, scribe
that resolves and stores it, the rmod registry that indexes it and the registry API types.
Keeping it in its own small crate, apart from [`rmod`](https://github.com/runeengine/rune/tree/main/crates/rmod) and its archive handling, lets
each of them read the same structs without pulling in packaging dependencies (like
[`rpak_manifest`](https://github.com/runeengine/rune/tree/main/crates/rpak_manifest) does for the manifests of projects).

## Format

```toml
[mod]
name = "minimal_mod"
version = "0.1.0"
description = "A minimal mod"            # optional
entry = "minimal_mod.wasm"               # relative to rmod.toml

[compat]                                 # optional: the runtimes it works with
some-runtime = "0.3"                     # and the versions of each that will do

[runtime.some-runtime]                   # optional: settings that only that runtime reads

[config]                                 # optional: the mod takes a config
schema = "config.schema.json"            # JSON Schema of it, relative to rmod.toml

[dependencies]                           # optional
physics = "@alice/physics@1.2"           # a mod of a registry, and the versions that will do
```

- `[compat]` names runtimes, any one of which is enough. Every value is a version requirement as in
  `[dependencies]`, whatever the runtime. Without the table, the mod works with any runtime.
- A mod has a bare name, as here, or one in a scope: `@alice/minimal_mod`. Scopes have lowercase
  letters, digits and `-`, as logins of registries do.
- The keys of `[dependencies]` are aliases, which only this file uses: `Manifest::dependencies` has
  the mods by their own names. `physics = "1.2"` is the mod whose own name is `physics`.
- `[config]` says that the mod takes a config, and names its
  [schema](https://github.com/runeengine/rune/tree/main/crates/rmod#config-schemas). Projects write it in
  `config/<alias>.toml`, which is checked but not given to the mod yet.

In a mod directory, the version can be taken from the manifest of another package manager, so that
it is written once:

```toml
[mod]
version = { from = "Cargo.toml" }        # or "package.json"
```

- The path is relative to `rmod.toml`, and can lead out of the mod directory (`../package.json`).
- From a `Cargo.toml`, `version.workspace = true` is followed to the workspace. Cargo itself is not
  needed.
- Packages have the version itself: `inherit_version` puts it in when a mod is published, stored
  or packed. An archive whose `rmod.toml` names a file instead is refused.
- `scribe` from before this cannot read such a mod directory.

The format is a draft and will change. Its rules are in
[`docs/design/rmod-format.md`](https://github.com/runeengine/rune/blob/main/docs/design/rmod-format.md).

## Usage

```rust
use rmod_manifest::Manifest;

let manifest = Manifest::from_mod_dir("path/to/mod")?;
```
