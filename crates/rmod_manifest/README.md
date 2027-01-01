# rmod_manifest (`runeengine_rmod_manifest`)

Data model and parser for `rmod.toml`, the manifest of a mod, as
[specified in `docs/spec/rmod.md`](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#the-manifest).

The manifest is read by everything that looks at a mod: the runtimes that load it, scribe
that resolves and stores it, the rmod registry that indexes it and the registry API types.
Keeping it in its own small crate, apart from [`rmod`](https://github.com/runeengine/rune/tree/main/crates/rmod) and its archive handling, lets
each of them read the same structs without pulling in packaging dependencies (like
[`rpak_manifest`](https://github.com/runeengine/rune/tree/main/crates/rpak_manifest) does for the manifests of projects).

- `Manifest::dependencies` has the mods a mod depends on by their own names, not the aliases of the file, each with
  the versions that will do and [what the mod writes in its config](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#what-a-mod-writes-in-their-configs).
- `Manifest::from_mod_dir` also reads a version that is
  [taken from another file](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#a-version-from-another-file). Packages have the version itself, which
  `inherit_version` puts in.
- Text editors check the file by a [JSON Schema](https://dist.runeengine.org/schemas/rmod.schema.json), which is
  `rmod.schema.json` here and is tested against what reads the file. Whoever changes the format changes both.

## Usage

```rust
use rmod_manifest::Manifest;

let manifest = Manifest::from_mod_dir("path/to/mod")?;
```
