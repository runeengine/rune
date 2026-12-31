# The rmod format

Status: draft design. Implemented. The details of the files are in the READMEs of
[`rmod_manifest`](../../crates/rmod_manifest) (`rmod.toml`), [`rmod`](../../crates/rmod) (archives and
hashes) and [`rmod_api`](../../crates/rmod_api) (the registry's API).

What a mod is outside the runtime that loads it: its manifest, its archive, and what a registry says of
it. These name no runtime of their own. Which runtimes a mod works with is something its author
writes, as the name and version are. [The rpak format](rpak-format.md) does the same for projects.

## The manifest

```toml
[mod]
name = "@alice/physics"                  # or without a scope: "physics"
version = "1.2.0"
description = "Rigid bodies"             # optional
entry = "physics.wasm"                   # the component, relative to this file

[compat]                                 # optional: the runtimes it works with
some-runtime = "0.3"
other-runtime = ">=1.2, <3"

[runtime.some-runtime]                   # optional: settings only that runtime reads

[config]                                 # optional: the mod takes a config
schema = "config.schema.json"            # its JSON Schema, relative to this file

[dependencies]                           # optional
math = "@alice/math@0.3"
```

| Table | Holds | Read by |
|---|---|---|
| `[mod]` | What the mod is | Everything |
| `[compat]` | The runtimes, and versions of them, it works with | Everything |
| `[config]` | The [schema of its config](mod-config.md) | Everything |
| `[dependencies]` | The mods it uses | Everything |
| `[runtime.<name>]` | Settings for one runtime | That runtime |

## `[compat]`

Each key is the name of a runtime, and its value the versions that will do. An rpak's manifest has the
same table, by the same rules.

- **Any one of them is enough**: the mod works with each runtime listed, at those versions.
- **Without the table, or with an empty one**, any version of any runtime will do.
- **Listing some runtimes means not for the others**: a runtime refuses a mod that lists others but
  not itself.
- **Names** have ASCII letters, digits, `-` and `_`, which are what a TOML key can have without quotes.
  The format knows no name in particular.

### Versions

Every value is a [SemVer](https://semver.org) requirement, as Cargo writes them and as in
`[dependencies]`:

| Value | Versions that will do |
|---|---|
| `"1.2"` | From 1.2.0 up to, not including, 2.0.0: the same as `"^1.2"` |
| `"0.3"` | From 0.3.0 up to, not including, 0.4.0 |
| `">=0.2, <0.5"` | Those that meet every condition |
| `"=0.3.2"` | That one |
| `"*"` | Any |

There is no `||`. A manifest with a value that is not a requirement is refused as a whole, whichever
runtime it is for.

- **Checked for every runtime**, not only by the one it is for: a registry never replaces a version,
  so a mistake that it let through would stay. It can check without knowing the runtime.
- **Tools can compare them** for any runtime, such as to pick the versions of a mod that work with all
  that a project allows.
- **A runtime with versions of another kind** has to choose numbers of this kind for `[compat]`.
  Accepting other kinds later would break nothing that is published, while refusing them later would.

The index of a registry has the same table for each version, as `compat`, with the requirements
written out: `"0.3"` is `"^0.3"` there.

## `[runtime.<name>]`

The name is the one in `[compat]`. Other runtimes' tables are ignored, and what is in them is not
checked. The rules are those of [rpaks](rpak-format.md#runtimename).

## What this does not make neutral

- **The entry**: a component imports the host API of the runtimes it is for. `[compat]` says which these
  are, and nothing checks that yet.
- **Names a registry reserves by default**: `rune` and others of the project that makes it. They are
  a setting of each registry, not part of the format.
