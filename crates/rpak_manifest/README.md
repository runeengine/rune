# rpak_manifest (`runeengine_rpak_manifest`)

Data model and parser for the manifest at the root of a project, such as a game, and for its lockfile,
the mods it was resolved to.

It reads [scenes](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#scenes) too (`Scene`).

The manifest and lockfile are [specified in `docs/spec/rpak.md`](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#the-manifest). In an rpak they are `rpak.toml` and
`rpak.lock`; in a project directory each runtime has its own names for them, such as `rune.toml` and
`rune.lock`.

No runtime is known here: what is a runtime's own, such as its name in `[compat]`, is given by whoever
uses this crate. For Rune, that is in [`rune_manifest`](https://github.com/runeengine/rune/tree/main/crates/rune_manifest).
It is its own small crate, as [`rmod_manifest`](https://github.com/runeengine/rune/tree/main/crates/rmod_manifest)
is for mods, so that what only reads manifests does not need [`rpak`](https://github.com/runeengine/rune/tree/main/crates/rpak).

Reading a manifest ignores unknown tables at the top level. `check_top_level` refuses them, as what packs
a project has to.

## Usage

```rust
use rpak_manifest::{Lockfile, Manifest};

let manifest = Manifest::from_path("path/to/project/engine.toml")?;
let versions = manifest.compat.versions("engine")?;
let lock: Option<Lockfile> = Lockfile::from_path("path/to/project/engine.lock")?;
```
