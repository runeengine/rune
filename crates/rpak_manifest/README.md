# rpak_manifest (`runeengine_rpak_manifest`)

Data model and parser for the manifest at the root of a project, such as a game, and for its lockfile,
the mods it was resolved to.

In an rpak they are `rpak.toml` and `rpak.lock` (see
[`docs/design/rpak-format.md`](https://github.com/runeengine/rune/blob/main/docs/design/rpak-format.md)). In a project
directory each runtime has its own names for them, such as `rune.toml` and `rune.lock`.

No runtime is known here: what is a runtime's own, such as its name in `[compat]`, is given by whoever
uses this crate. For Rune, that is in [`rune_manifest`](https://github.com/runeengine/rune/tree/main/crates/rune_manifest).
It is its own small crate, as [`rmod_manifest`](https://github.com/runeengine/rune/tree/main/crates/rmod_manifest)
is for mods, so that what only reads manifests does not need [`rpak`](https://github.com/runeengine/rune/tree/main/crates/rpak).

## Manifest

```toml
[project]
name = "minimal"                         # or in a scope: "@alice/minimal"
title = "Minimal"                        # optional: what people see
version = "0.1.0"
description = "A minimal project"   # optional

[compat]                                 # optional
rune = "0.3"                             # Rune versions the project works with

[mods]                                   # optional
physics = "@alice/physics@1.2"           # a mod of a registry, and the versions that will do
ui = "0.3"                               # a mod in the store whose own name is `ui`
my_mod = { path = "../my_mod" }          # local mod directory

[runtime.rune]                           # optional: settings that only Rune reads; it has none yet
```

- `name` says which project it is, and has the characters of a mod's name. Only publishing needs a
  scope, and only a registry checks it. `title` can have any characters.
- `[compat]` has the runtimes the project works with. Any one of them is enough, and a runtime only
  reads its own: a project with others but not `rune` is not for Rune. Every value has to be a
  version requirement, though, whatever the runtime.
- Unknown fields are ignored, but `check_top_level` refuses unknown tables at the top level, which
  rpaks cannot have.

The keys of `[mods]` are aliases: what the project calls each mod, whatever its own name is. Two
mods called `physics`, in different scopes, get different aliases; the same mod cannot have two.
The value says which mod it is. After the leading `@`, the next `@` parts its name from the
versions that will do, which cannot be left out: `"@bob/physics@>=1.2, <2"`. `{ version = "0.3" }`
is the same as `"0.3"`, and does not take a name.

`path` points to the mod's directory (not to a `.wasm` file), relative to the directory
containing the manifest. Mods installed from the registry are unpacked into a directory with
the same layout, so the runtime handles both kinds the same way.

## Lockfile

Written next to the manifest and committed with it. It pins every mod taken from a
registry or the store, so that every machine gets the same mods; `path` dependencies are not
in it.

```toml
# Generated from the manifest of the project. Do not edit by hand.
version = 1

[[mod]]
name = "@alice/physics"
version = "1.2.0"
source = "registry+https://mods.example.com"   # or "local", for `scribe store add`
content_hash = "6ee4d01132d13faddfa7c3348109faa9069c4e772ba5fd8b2f164b5627023517"
```

`name` is the mod's own name, not its alias.

`content_hash` is the mod's [content hash](https://github.com/runeengine/rune/tree/main/crates/rmod): the SHA-256 of its `rmod.toml` and the files that names,
independent of the archive they were downloaded in, so a mod is the same whichever registry or
archive format it came from, and a mod bundled unpacked in an rpak can be checked against it.
The same lockfile format is used for rpaks.

## Usage

```rust
use rpak_manifest::{Lockfile, Manifest};

let manifest = Manifest::from_path("path/to/project/engine.toml")?;
let versions = manifest.compat.versions("engine")?;
let lock: Option<Lockfile> = Lockfile::from_path("path/to/project/engine.lock")?;
```
