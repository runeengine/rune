# The rmod format

Status: draft design. Implemented. This is why the format is as it is. What it is, and what has to be
followed, is in its [specification](../spec/rmod.md) alone. The registry's API is in the README of
[`rmod_api`](../../crates/rmod_api).

What a mod is outside the runtime that loads it: its manifest, its archive, and what a registry says of
it. These name no runtime of their own. Which runtimes a mod works with is something its author
writes, as the name and version are. [The rpak format](rpak-format.md) does the same for projects.

## The manifest

It has [these tables](../spec/rmod.md#the-manifest), told apart by who reads them:

| Table | Holds | Read by |
|---|---|---|
| `[mod]` | What the mod is | Everything |
| `[compat]` | The runtimes, and versions of them, it works with | Everything |
| `[config]` | The [schema of its config](mod-config.md) | Everything |
| `[dependencies]` | The mods it uses, and what it writes in [their configs](mod-config.md#mods-that-mods-depend-on) | Everything |
| `[runtime.<name>]` | Settings for one runtime | That runtime |

## `[compat]`

An rpak's manifest has the same table, by [the same rules](../spec/rmod.md#runtimes). The format knows
no name of a runtime in particular.

### Versions

Every value is a requirement, as those in `[dependencies]` are, whichever runtime it is for.

- **Checked for every runtime**, not only by the one it is for: a registry never replaces a version,
  so a mistake that it let through would stay. It can check without knowing the runtime.
- **Tools can compare them** for any runtime, such as to pick the versions of a mod that work with all
  that a project allows.
- **A runtime with versions of another kind** has to choose numbers of this kind for `[compat]`.
  Accepting other kinds later would break nothing that is published, while refusing them later would.

The index of a registry has the same table for each version, as `compat`, with the requirements
written out: `"0.3"` is `"^0.3"` there.

## `[runtime.<name>]`

The name is the one in `[compat]`. Why there is such a table is told for [rpaks](rpak-format.md#runtimename).

For Rune, it has [what a mod requires of the runtime](mod-requires.md).

## Keywords in schemas of configs

A schema can have keywords that JSON Schema does not know, told apart by what they start with:

| | Of | Known by |
|---|---|---|
| `x-rmod-` | The format, such as [`x-rmod-project-only`](mod-config.md#items-that-only-the-project-decides) and [`x-rmod-asset`](mod-config.md#assets) | Everything that checks schemas |
| `x-<name>-` | One runtime, such as `x-rune-` of Rune, which has none yet | That runtime, whose tools [give them](rpak-format.md#what-the-crates-know-of-runtimes) to `rmod` |

What means the same for every runtime is of the format. Which files are images does not quite, so the format names
those that every runtime reads, and a runtime's tools say which others it does.

## What this does not make neutral

- **The entry**: a component imports the host API of the runtimes it is for. `[compat]` says which these
  are, and nothing checks that yet.
- **The registry**: it checks schemas by the keywords of Rune. The names it always reserves are only those of
  the formats, such as `rmod`, and [others are a setting](registries.md#reserved-names).
