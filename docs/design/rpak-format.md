# The rpak format beyond Rune

Status: draft design. Implemented, but for what needs a registry for rpaks:
[checking scopes](#names) when one is published. The formats as they are now are in the READMEs of
[`rpak`](../../crates/rpak) and [`rpak_manifest`](../../crates/rpak_manifest).

How the manifest of an rpak can be a format of its own, that other runtimes than Rune's could read,
of which `rune.toml` is the form in a Rune project.

## Problem

Before this design:

- An rpak carried `rune.toml` as its manifest, so whatever reads rpaks had to know a name that
  belongs to one runtime.
- The Rune versions a project works with were in `[project] rune`, among its name and description.
  There was no place for another runtime. Mods had them in `[compat] rune` already.
- There was no place for settings that only one runtime understands. Unknown fields of `rune.toml`
  are ignored without a word, so anything could be put anywhere.
- `[project] name` could be anything, so it could not say which project something is.

It has to be settled before rpaks are shared: no release of `rune` makes or reads them yet, and what
is in archives is hard to change later.

## The manifest

```toml
[project]
name = "@alice/minimal"                  # or without a scope: "minimal"
title = "Minimal"                        # optional: what people see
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

## Names

`[project] name` says which project it is, and is written as the name of a mod is: lowercase ASCII
letters, digits, `_` and `-`, after a scope if it has one (`@alice/my_game`), by the same rules (see
[Scopes](registries.md#scopes)).

- **A scope is only needed to publish** to a registry. A project that is not published can be called
  `my_game`.
- **`title` is what people see**: optional, and in any characters. Without one, the name is shown.
  It comes from whoever made the rpak, so where it is shown it must not be read as anything else,
  such as commands to a terminal.
- **The scope is only a claim**: anyone can write `@alice` in a file. A registry checks, when an rpak
  is published, that whoever publishes it is a member of the scope, as it does for mods. An rpak that
  came as a file has had no such check, and its scope is not shown or used as proof of who made it.
- **File names**: `rune pack` names the file `my_game-0.1.0.rpak`, or `alice-my_game-0.1.0.rpak` for
  `@alice/my_game`. Two projects can get the same name that way, so what an rpak is comes from its
  manifest, never from its file name.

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
- **Every value is a version requirement**, as in `[mods]` and whatever the runtime is. A manifest with
  one that is not is refused (see [Versions](rmod-format.md#versions)).
- **Other runtimes are ignored**: Rune looks at `rune` alone. Of the others, it only checks that the
  names are [written right](#names-of-runtimes) and the values are requirements.
- **Listing others but not `rune` means not for Rune**, and Rune refuses to run it. Without
  `[compat]`, or with an empty one, any version of any runtime will do.
- **Mods follow the same rules** in [`rmod.toml`](rmod-format.md#compat). An rpak runs on a runtime only if the project and
  every mod in it work with that runtime.
- **A build is not a runtime**: Rune in a browser is the same release as the native one, so both are
  `rune`.

For a project, `compat.rune` is also what `rune run` picks a toolchain by, and says how those of its
mods have to fit (see [Choosing a version](toolchains.md#choosing-a-version)). For a mod it is only
checked.

Since unknown names are ignored, a misspelled one would be too. `rune pack` therefore warns about
names it does not know, and fails if the project is not for Rune.

### Names of runtimes

ASCII only: letters, digits, `-` and `_`, which are what a TOML key can have without quotes.

## `[runtime.<name>]`

The name is the one the runtime has in `[compat]`: `compat.rune` says which versions of Rune will
do, and `runtime.rune` how the project is run there. `rmod.toml` has the table too, for how a mod is
run, by the same rules.

- **Other runtimes' tables are ignored**, and what is in them is not checked.
- **They cannot change what the common tables mean**: `[runtime.rune]` cannot replace something in
  `[project]` or `[mods]`, nor in a mod's `[mod]` or `[dependencies]`, or registries and other tools
  would read them wrongly.
- **They do not say that a runtime works**: only `[compat]` does.
- **The top level is reserved** for the format. `rune pack` refuses a table it does not know there,
  or `[runtime]` would not keep runtimes' own tables out of it.

Rune has nothing to put in `[runtime.rune]` yet. Only the name and these rules are settled now.

## Replacing `[project] rune`

`[project] rune` is removed, not deprecated: nothing reads it or warns about it. Nobody relies on it
yet, and [nothing has to stay compatible](toolchains.md#while-the-runtime-is-at-00x) while the
runtime is at 0.0.x. The changelog says what to write instead.

A project that still has it is then taken to work with any version, as an unknown field is ignored.

## Why not

- **`[runtime] name = "rune"`**, with one runtime: a project can work with several, such as a fork
  of Rune or another implementation of its host API.
- **`[tool.<name>]`**, as in `pyproject.toml`: it invites settings of editors and other development
  tools, which would be shipped in every rpak, as the manifest is packed as it is.
- **`[metadata.<name>]`**, as in `Cargo.toml`: it does not look like something that changes how a
  project runs.
- **`[ext.<name>]`**: easily taken for mods, which are what extends a project.
- **`[platform.<name>]`**: reads as an operating system or a processor.

## What the crates know of runtimes

`rmod_manifest`, `rpak_manifest`, `rmod` and `rpak`, which read and write the formats, know no
runtime. What is one's own is given to them by whoever uses them, and for Rune it is written down
once, in `rune_manifest`:

| | Given to | For Rune |
|---|---|---|
| The name in `[compat]` | `Compat::versions` | `rune` |
| What its keywords start with in [schemas of configs](mod-config.md#the-schema) | `ConfigSchema::parse`, `Package::check_config_schema` | `x-rune-` |
| The manifest and lockfile in a project directory | `ProjectFiles` | `rune.toml`, `rune.lock` |

`rune_manifest` builds on these crates, and none of them on it. It also finds the two files in a project
directory, and re-exports the types of `rpak_manifest`, so that Rune's tools need only the one.

## What stays tied to Rune

This makes the manifest neutral, not the contents. Mods import Rune's host API, and assets have the
formats a release of Rune loads. Another runtime has to provide both to run the same rpak. Making
more of this neutral can wait until there is such a runtime.

## Open questions

- **Newer rpaks in older readers**: whether a reader refuses or ignores a top-level table it does not
  know, and whether the manifest needs a version of its format to tell. It has to be settled before
  0.1.0, when formats begin to be kept.
- **The same name twice**: who makes sure that two runtimes do not take the same one.
