# The rpak format beyond Rune

Status: draft design, nothing of it is implemented. What an rpak is today is in the README of
[`rpak`](../../crates/rpak), and the format of `rune.toml` in that of
[`rune_manifest`](../../crates/rune_manifest).

How the manifest of an rpak can be a format of its own, that other runtimes than Rune's could read,
of which `rune.toml` is the form in a Rune project.

## Problem

- An rpak carries `rune.toml` as its manifest, so whatever reads rpaks has to know a name that
  belongs to one runtime.
- The Rune versions a project works with are in `[project] rune`, among its name and description.
  There is no place for another runtime. Mods have them in `[compat] rune` already.
- There is no place for settings that only one runtime understands. Unknown fields of `rune.toml`
  are ignored without a word, so anything could be put anywhere.

It has to be settled before rpaks are shared: no release of `rune` makes or reads them yet, and what
is in archives is hard to change later.

## The manifest

```toml
[project]
name = "minimal"
version = "0.1.0"
description = "A minimal project"        # optional

[compat]                                 # optional: the runtimes it works with
rune = "0.3"
other-runtime = "1.2"

[mods]                                   # optional
physics = "@alice/physics@1.2"

[runtime.rune]                           # optional: settings only Rune reads

[runtime.other-runtime]                  # optional: settings only that runtime reads
```

| Table | Holds | Read by |
|---|---|---|
| `[project]` | What the project is | Everything |
| `[compat]` | The runtimes, and versions of them, it works with | Everything |
| `[mods]` | The mods it uses | Everything |
| `[runtime.<name>]` | Settings for one runtime | That runtime |

## `rune.toml` and `rpak.toml`

`rpak.toml` is the name of the format, and `rune.toml` its name in a Rune project, much as a
`Dockerfile` is a `Containerfile`. The contents are the same: every `rune.toml` is a valid
`rpak.toml`. What only Rune needs goes in `[runtime.rune]`, so that this stays true.

The comparison ends there. A `Dockerfile` is only read to build an image, while this manifest is
shipped, and read by registries, apps and runtimes. If archives could use any runtime's name for it,
all of those would have to know every name. So an archive has one:

| Where | Manifest | Lockfile |
|---|---|---|
| Project directory | `rune.toml` | `rune.lock` |
| Archive | `rpak.toml` | `rpak.lock` |

- **Packing renames, and changes nothing else**: the manifest stays as its author wrote it.
- **Unpacking to run names them back**: `rune run game.rpak` runs a project directory, and
  runtimes, the published ones included, refuse one without `rune.toml`.
- **A project directory only has `rune.toml`**: `rpak.toml` is not read there. Accepting both would
  need a rule for when both exist, and nothing needs it yet.

## `[compat]`

Each key is the name of a runtime, and its value the versions that will do.

- **Any one of them is enough**: the project works with each runtime listed, at those versions. It
  does not need them all. Conditions that must all hold, such as an operating system or a GPU, do
  not belong here, and would get a table of their own.
- **Other runtimes are ignored**: Rune looks at `rune` alone, and does not check the names or values
  of the others.
- **Listing others but not `rune` means not for Rune**, and Rune refuses to run it. Without
  `[compat]`, or with an empty one, any version of any runtime will do, as without
  `[project] rune` today.
- **Mods follow the same rules** in `rmod.toml`. An rpak runs on a runtime only if the project and
  every mod in it work with that runtime. `rmod.toml` refuses unknown keys in `[compat]` today, and
  has to allow them.
- **A build is not a runtime**: Rune in a browser is the same release as the native one, so both are
  `rune`.

For a project, `compat.rune` is also what `rune run` picks a toolchain by, as `[project] rune` is
now (see [Rune toolchains](toolchains.md)). For a mod it is only checked. How requirements are read,
and how those of a project and its mods have to fit, stays the same.

Since unknown names are ignored, a misspelled one would be too. `rune pack` therefore warns about
names it does not know, and fails if the project is not for Rune.

## `[runtime.<name>]`

The name is the one the runtime has in `[compat]`: `compat.rune` says which versions of Rune will
do, and `runtime.rune` how the project is run there.

- **Other runtimes' tables are ignored**, and what is in them is not checked.
- **They cannot change what the common tables mean**: `[runtime.rune]` cannot replace something in
  `[project]` or `[mods]`, or registries and other tools would read the project wrongly.
- **They do not say that a runtime works**: only `[compat]` does.
- **The top level is reserved** for the format. `rune pack` refuses a table it does not know there,
  or `[runtime]` would not keep runtimes' own tables out of it.

Rune has nothing to put in `[runtime.rune]` yet. Only the name and these rules are settled now.

## Changing from `[project] rune`

- **New `rune`, old project**: `[project] rune` is still read, with a warning that says what to write
  instead. Having it and `[compat]` both is an error.
- **In archives** it is refused, and so `rune pack` asks for the change first. No release has made an
  rpak with it.
- **Old `rune`, new project**: released versions ignore `[compat]`, and take the project to work with
  any version. They may run it with a runtime that does not fit. Nothing can be done about it in
  them, so the changelog has to say it.
- **Old `rune` and `scribe`, new mod**: they refuse an `rmod.toml` with another runtime in
  `[compat]`. One with `rune` alone reads as before.

## Why not

- **`[runtime] name = "rune"`**, with one runtime: a project can work with several, such as a fork
  of Rune or another implementation of its host API.
- **`[tool.<name>]`**, as in `pyproject.toml`: it invites settings of editors and other development
  tools, which would be shipped in every rpak, as the manifest is packed as it is.
- **`[metadata.<name>]`**, as in `Cargo.toml`: it does not look like something that changes how a
  project runs.
- **`[ext.<name>]`**: easily taken for mods, which are what extends a project.
- **`[platform.<name>]`**: reads as an operating system or a processor.

## What stays tied to Rune

This makes the manifest neutral, not the contents. Mods import Rune's host API, and assets have the
formats a release of Rune loads. Another runtime has to provide both to run the same rpak. Making
more of this neutral can wait until there is such a runtime.

## Steps

1. Read `[compat]` in `rune.toml`, with the change from `[project] rune`, and allow other runtimes in
   that of `rmod.toml`. `rune new`, the examples and the book write the new form.
2. Name the files `rpak.toml` and `rpak.lock` in archives, and back when unpacking. The browser
   prototype and the index of [Downloading only what changed of an rpak](rpak-downloads.md) use the
   archive's names, and follow.
3. Refuse unknown top-level tables in `rune pack`, and reserve `[runtime]`.

All of them come before a release that has `rune pack`.

## Open questions

- **Newer rpaks in older readers**: whether a reader refuses or ignores a top-level table it does not
  know, and whether the manifest needs a version of its format to tell.
- **Names of runtimes**: which characters they have, and who makes sure that two runtimes do not take
  the same one.
- **`[runtime.<name>]` in `rmod.toml`**: whether mods need it too.
- **How long** `[project] rune` is still read.
