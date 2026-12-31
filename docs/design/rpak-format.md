# The rpak format beyond Rune

Status: draft design. Implemented, but for what needs a registry for rpaks:
[checking scopes](#names) when one is published. This is why the format is as it is. What it is, and what
has to be followed, is in the specifications of [rpaks](../../spec/rpak.md) and
[rmods](../../spec/rmod.md) alone.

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

It has [four tables](../../spec/rpak.md#the-manifest), told apart by who reads them:

| Table | Holds | Read by |
|---|---|---|
| `[project]` | What the project is | Everything |
| `[compat]` | The runtimes, and versions of them, it works with | Everything |
| `[mods]` | The mods it uses | Everything |
| `[runtime.<name>]` | Settings for one runtime | That runtime |

## Names

`[project] name` is written [as the name of a mod is](../../spec/rmod.md#names), so that it says which
project it is, and one rule serves both (see [Scopes](registries.md#scopes)).

- **A scope is only needed to publish** to a registry. A project that is not published can be called
  `my_game`.
- **`title` is apart from it**, since what people see should be in any characters, which something that
  names files and addresses cannot be.
- **The scope is only a claim**: anyone can write `@alice` in a file. A registry checks, when an rpak
  is published, that whoever publishes it is a member of the scope, as it does for mods. An rpak that
  came as a file has had no such check.

## `rune.toml` and `rpak.toml`

`rpak.toml` is the name of the format, and `rune.toml` its name in a Rune project, much as a
`Dockerfile` is a `Containerfile`. The contents are the same: every `rune.toml` is a valid
`rpak.toml`. What only Rune needs goes in `[runtime.rune]`, so that this stays true.

The comparison ends there. A `Dockerfile` is only read to build an image, while this manifest is
shipped, and read by registries, apps and runtimes. If archives could use any runtime's name for it,
all of those would have to know every name. So an archive has [one](../../spec/rpak.md#the-project-directory).

- **Packing renames, and changes nothing else**: the manifest stays as its author wrote it.
- **Unpacking to run names them back**: `rune run game.rpak` runs a project directory, and
  runtimes, the published ones included, refuse one without `rune.toml`.
- **A project directory only has `rune.toml`**: `rpak.toml` is not read there. Accepting both would
  need a rule for when both exist, and nothing needs it yet.

## `[compat]`

[The rules](../../spec/rmod.md#runtimes) are the same for projects and mods.

- **Any one of the runtimes is enough**, since a project runs on one at a time. Conditions that must
  all hold, such as an operating system or a GPU, do not belong here, and would get a table of their own.
- **What is said of other runtimes is not checked**, not even that it is versions: Rune cannot know how
  they write them.
- **Listing others but not `rune` means not for Rune**, so that an author can say so. Leaving the table
  out says nothing, and so excludes nothing.
- **A build is not a runtime**: Rune in a browser is the same release as the native one, so both are
  `rune`.

For a project, `compat.rune` is also what `rune run` picks a toolchain by, and says how those of its
mods have to fit (see [Choosing a version](toolchains.md#choosing-a-version)). For a mod it is only
checked.

Since unknown names are ignored, a misspelled one would be too. `rune pack` therefore warns about
names it does not know, and fails if the project is not for Rune.

The names of runtimes have only the characters that a TOML key can have without quotes.

## `[runtime.<name>]`

The name is the one the runtime has in `[compat]`: `compat.rune` says which versions of Rune will
do, and `runtime.rune` how the project is run there. `rmod.toml` has the table too, for how a mod is
run.

- **They cannot change what the common tables mean**, or registries and other tools, which do not read
  them, would read the rest wrongly.
- **The top level is reserved**, or `[runtime]` would not keep runtimes' own tables out of it. So
  `rune pack` refuses a table it does not know there.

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
| The name in `[compat]` | `Compat::versions_of`, `Manifest::versions_of` | `rune` |
| Its keywords in [schemas of configs](mod-config.md#the-schema) | `ConfigSchema::parse`, `Package::check_config_schema` | `x-rune-asset`; no others may start with `x-rune-` |
| The manifest and lockfile in a project directory | `ProjectFiles` | `rune.toml`, `rune.lock` |

So these crates read the versions of a runtime only when asked for that runtime. That `compat.rune` is a
version requirement is checked by the tools and registries of Rune.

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
