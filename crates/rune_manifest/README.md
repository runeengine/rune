# rune_manifest (`runeengine_manifest`)

Reads `rune.toml`, the manifest at the root of a Rune project, and `rune.lock`, the mods it was
resolved to, and has what else is Rune's own in the formats of projects and mods.

The formats are for any runtime. What can be in the two files is
[specified in `docs/spec/rpak.md`](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#the-manifest), and their
types are those of [`rpak_manifest`](https://github.com/runeengine/rune/tree/main/crates/rpak_manifest), re-exported here.
This crate adds what that, [`rpak`](https://github.com/runeengine/rune/tree/main/crates/rpak) and
[`rmod`](https://github.com/runeengine/rune/tree/main/crates/rmod) are given for Rune:

| | |
|---|---|
| `MANIFEST_FILE_NAME`, `LOCK_FILE_NAME`, `PROJECT_FILES` | `rune.toml` and `rune.lock` |
| `RUNTIME_NAME` | `rune`, in `[compat]` and `[runtime.<name>]` |
| `Feature`, `Features`, `required_features`, `check_runtime_table`, `undeclared_features`, `scene_features` | What mods, and the scenes of a project, [require of the runtime](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#runtimes) |
| `CONFIG_KEYWORDS` | What its keywords in schemas of configs start with, `x-rune-`. There are none yet |
| `check_asset` | Which files are images to it, for `x-rmod-asset` in such schemas |
| `COMPONENTS` | What Rune has for [scenes](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#scenes), such as `rune.transform`, with schemas |
| `component_name`, `scenes_to_json` | What the runtime gets of scenes |

It is shared by the tools of Rune: the rune CLI, scribe and the registries.

## Usage

```rust
use rune_manifest::{Lockfile, Manifest};

let manifest: Manifest = rune_manifest::read_manifest("path/to/project")?;
let versions = rune_manifest::project_versions(&manifest)?;
let lock: Option<Lockfile> = rune_manifest::read_lockfile("path/to/project")?;
```
