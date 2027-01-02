# The rpak format

Status: draft. Until the Rune runtime is 1.0.0, it can change without notice, and old forms
are not supported.

An rpak is a packaged project, such as a game: its manifest, every mod it uses, their configs, its
scenes and its assets. This says what an rpak has to be, for whoever writes a project or a tool that makes or reads
them. It is for any runtime. Why it is so is in the [design documents](../design).

The "r" stands for *runtime*, as in [rmod](rmod.md): an rpak is a package that a runtime runs. Rune is one
such runtime.

The mods in it are as in [the rmod format](rmod.md), which also defines [names](rmod.md#names),
[versions](rmod.md#versions) and [runtimes](rmod.md#runtimes). "Must", "must not", "should" and "may"
are meant as there.

- [The project directory](#the-project-directory)
- [The manifest](#the-manifest)
- [The lockfile](#the-lockfile)
- [Configs](#configs)
- [Scenes](#scenes)
- [Assets](#assets)
- [Archives](#archives)
- [Running one](#running-one)
- [Not settled](#not-settled)

## The project directory

A project is a directory with

| | In a directory | In an [archive](#archives) |
|---|---|---|
| The [manifest](#the-manifest) | Named by the runtime | `rpak.toml` |
| The [lockfile](#the-lockfile), optional | Named by the runtime | `rpak.lock` |
| [Configs](#configs) of mods, optional | `config/<alias>.toml` | The same |
| [Scenes](#scenes), optional | `scenes/<name>.toml` | The same |
| [Assets](#assets), optional | `assets/` | The same |
| The mods in `[mods]` | Anywhere | `mods/<alias>/` |
| The mods that only [others depend on](#what-mods-depend-on) | Anywhere | `deps/<name>/` |
| What is left out of the assets, optional | `.rpakignore` | None |

Each runtime has its own names for the manifest and lockfile in a directory. For Rune they are
`rune.toml` and `rune.lock`. In an archive they are the same for every runtime. What is in the files does
not differ.

## The manifest

[TOML](https://toml.io) in UTF-8:

```toml
[project]
name = "@alice/my_game"
version = "0.1.0"
title = "My Game"                        # optional
description = "A game about enemies"     # optional

[compat]                                 # optional
rune = "0.3"

[mods]                                   # optional
enemies = "@alice/enemies@0.1"
ui = "0.3"
level = { path = "mods/level" }

[runtime.rune]                           # optional
```

The top level is reserved for the format: a manifest must have no table or key there but these four.
Whatever makes an archive must refuse others. A reader ignores them, and keys it does not know in
`[project]` and in the tables of mods.

### `[project]`

| Key | | |
|---|---|---|
| `name` | Required | Which project it is, written as the [name](rmod.md#names) of a mod |
| `version` | Required | Its [version](rmod.md#versions) |
| `title` | Optional | What people see, in any characters |
| `description` | Optional | Text for people |

- Where a project has no `title`, its name is shown.
- `title` and `description` come from whoever made the project. Whatever shows them must not let them be
  read as anything but text, such as commands to a terminal.
- A name in a scope does not prove who made the project. It must not be shown as if it did, unless a
  registry has checked it.

### `[compat]` and `[runtime.<name>]`

By [the same rules](rmod.md#runtimes) as for mods.

### `[mods]`

The mods of the project. Each key is an alias: what the project calls the mod, in the whole of an rpak.
It must be a [bare name](rmod.md#names). Each value says which mod it is:

| Written | The mod |
|---|---|
| `alias = "@scope/name@<requirement>"` | `@scope/name` |
| `name = "<requirement>"` | The one whose own name is `name`, without a scope |
| `name = { version = "<requirement>" }` | The same |
| `alias = { path = "<directory>" }` | The one in that directory, relative to the manifest |

- With a `path` there may be a `version` too, which the mod in the directory must match.
- The same mod must not be there twice, under two aliases.
- Mods that others [depend on](rmod.md#dependencies) need not be there. A project names one to configure it,
  or to have a say in its version.
- In an archive, a `path` is where the mod was for the project's author. A reader must not use it.

### What mods depend on

A project has these mods and all that they depend on, directly or through others. There is one version of
each mod in it, which must match every requirement on it: that in `[mods]`, and those of all mods that
depend on it. If there is no such version, the project cannot run.

- Which of the versions that match is taken is up to the tool, but for what the [lockfile](#the-lockfile) says.
- A mod that is given by `path` is the one that others depend on by its name.

## The lockfile

Says exactly which mods a project was resolved to, so that every machine gets the same. It is written by
tools, in TOML:

```toml
version = 1

[[mod]]
name = "@alice/enemies"
version = "0.1.2"
source = "registry+https://mods.example.com"
content_hash = "6ee4d01132d13faddfa7c3348109faa9069c4e772ba5fd8b2f164b5627023517"
```

`version` is that of the format of the file. A reader must refuse one it does not know. There is one
`[[mod]]` for each mod, also for those that only [others depend on](#what-mods-depend-on), with all of these
and nothing else:

| Key | |
|---|---|
| `name` | The mod's own [name](rmod.md#names), not its alias. No two may be the same |
| `version` | Its [version](rmod.md#versions) |
| `source` | `registry+<base URL>`, where a `/` at the end does not matter, or `local` for one that was added to the store of a machine by hand |
| `content_hash` | Its [content hash](rmod.md#the-content-hash) |

- Mods with a `path` must not be locked by whatever writes the file: they are the project's own.
- Where an rpak says its mods came from is only the word of whoever made it.

## Configs

A project configures a mod in `config/<alias>.toml`, by the alias it has in `[mods]`. The file is TOML in
UTF-8.

- There must be such a mod, and it must [take a config](rmod.md#config). One that only others depend on has
  no alias, so there is no file for it.
- Nothing else may be in `config/`. In a project directory, tools must pass over what has a name that
  starts with `.`, `Thumbs.db` and `desktop.ini`, and must not package them.
- A config must fit the [schema](rmod.md#config-schemas) of the mod, once it is made JSON as below and
  [what mods write in it](#what-mods-write-in-configs) is added. A file that is missing counts as an empty one.
- Assets that they name for [`x-rmod-asset`](rmod.md#assets-in-schemas) must be there.
- They are not secret: whoever has the rpak can read them.

What is checked by the schema is this JSON:

| TOML | JSON |
|---|---|
| Table, array, string, boolean, integer | The same |
| Float | Number. `nan` and `inf` must be refused |
| Date, time | String, as written in TOML |

The mod gets this JSON, also when there is no file for it. How it gets it is up to the runtime.

Values that are missing must not be filled in from `default` in the schema: the mod has to know them.

Whatever makes an archive should check configs by the schemas, and whatever gives them to mods must do so
before. One that only reads an archive need not.

### What mods write in configs

A mod can write in the configs of those it depends on, with
[`config` and `bind`](rmod.md#what-a-mod-writes-in-their-configs). The config that a mod gets has what the project
writes, and what all mods that depend on it do.

- **Each item must have one writer only**: the project or one mod. Two must not write the same, even if the values
  are equal, or if one is in `bind` and gets no value. Nor may one write what is inside an item of another.
- An item is any value but a table. A table is not one, and several can write in it, but for what `bind` names,
  which is one item with all that is in it. An empty table is there if nothing else is in its place.
- `bind` passes on what the mod is given in the end, by the project and by other mods. An item that has no value,
  neither there nor in `config`, is left out.
- A mod that takes no config must not be given one.
- Mods must leave to the project the items that [only that decides](rmod.md#items-that-only-the-project-decides).
- Mods must not pass items on with `bind` in a circle.

Whatever installs mods should refuse those that cannot be used together. Since each mod can pass something on
several times, readers must limit how large and how deep configs get. Rune's tools take 32 MiB for all together, and
100 levels.

## Scenes

A scene is a list of entities that a project places, each with components and their values. It is in
`scenes/<name>.toml`, TOML in UTF-8, where `<name>` is a [bare name](rmod.md#names):

```toml
[[entity]]
rune.camera = {}

[[entity]]
name = "boss"                            # optional
mods.enemies.enemy = { speed = 5 }       # the component `enemy` of the mod `enemies` in [mods]
rune.transform = { position = [10, 0] }  # a component that the runtime `rune` has

[[entity]]
scene = "camp"                           # all that is in scenes/camp.toml

[[entity]]
mods.ui.button = {}
on.mods.ui.button.pressed = [
    { to = "boss", do = "mods.enemies.enemy.wake" },
    { do = "mods.enemies.alert" },       # for the whole mod
]
```

The top level must have nothing but `[[entity]]`, and an entity nothing but these, all of which are optional:

| Key | |
|---|---|
| `name` | Text. No two entities in a scene may have the same |
| `scene` | The name of another scene, [which is in the entity](#scenes-in-scenes) |
| `mods.<alias>.<component>` | The values of a [component](rmod.md#componentsname) of a mod, by the alias it has in `[mods]` |
| `<runtime>.<component>` | The values of a component that a [runtime](rmod.md#runtimes) has |
| `on.mods.<alias>.<component>.<signal>` | What happens when a component of the entity [gives a signal](#signals-and-actions) |

- The values of a component are a table. Without any, it is there with `{}`: an entity has only the components that
  are written.
- They must fit the [schema](rmod.md#schemas-of-components) of the component, once they are made [JSON](#configs) as
  a config. Values that are missing must not be filled in from it, and assets must be there, as for configs.
- There must be such a mod, and it must have such a component. One that only others depend on has no alias, so its
  components cannot be placed.
- Which components a runtime has is up to it. It ignores those of others. Tools should refuse a runtime that they do
  not know and that is not in `[compat]`, since most likely it is mistyped.
- Nothing else may be in `scenes/`, but for the same files as in `config/`.

The entities of the scene called `main`, if there is one, must be there before any mod runs. Those of others are there
only where an entity has them. How a mod finds entities, and whether it can show scenes itself, is up to the runtime.

Whatever makes an archive should check scenes by the schemas, and whatever runs a project must do so before. One
that only reads an archive need not.

### Scenes in scenes

An entity with `scene` has all entities of that scene in it. They are there when it is, and go when it does.

- There must be such a scene. None may be in itself, through others too, whether `main` has it or not.
- It may be in any number of entities. Each has entities of its own, so a name can be in the project more than once.
- How the components of the entity affect what is in it, such as its place, is up to the runtime.

### Signals and actions

`on` joins the [signals](rmod.md#componentsname) of the components of an entity to actions. Each signal has a list of
tables with nothing but

| Key | | |
|---|---|---|
| `do` | Required | The action, as `mods.<alias>.<component>.<action>`, or `mods.<alias>.<action>` for [one of the mod itself](rmod.md#actionsname) |
| `to` | Optional | The `name` of the entity that is told to do it, in the same scene. Without it, it is the entity itself. It must not be there for an action of a mod itself |

- The entity must have the component of the signal in the scene, and the one that is told that of the action, unless
  a mod itself is. Their mods must declare both.
- When the entity gives the signal, each in the list is told once to do its action. In which order is up to the
  runtime, and how mods give signals and learn of actions.
- Where a scene is [in several entities](#scenes-in-scenes), `to` is the one that was placed with the entity.
- An entity that is gone is told nothing.

## Assets

The files in `assets/`, at any depth. What they may be is up to the runtime, but for the images that [every one
reads](rmod.md#assets-in-schemas).

Their paths must be written as [those in the manifest of a mod](rmod.md#paths), without empty parts, `\`, `:`
or control characters. No two may be the same when upper and lower case are taken as equal, nor may one
then be a directory of another. Directories may differ in case only.

When a project is packaged, some are left out:

- Those whose names start with `.`, `Thumbs.db` and `desktop.ini`, and what is in directories called so.
- Those that `.rpakignore`, next to the manifest, leaves out. It is written as a
  [`.gitignore`](https://git-scm.com/docs/gitignore), with paths from the project directory, and can take
  back what would be left out without it:

```gitignore
# What assets are made from
*.psd
/assets/raw/
!/assets/.keep
```

It is only about assets. `.gitignore` itself must not be read, since assets that are built may not be in
Git. Whatever packages a project should tell its author what was left out.

## Archives

An archive is a compressed tar file, by [the same rules](rmod.md#archives) for entries and paths as those
of mods. It holds

```text
rpak.toml                      the manifest
rpak.lock                      the lockfile, if there is one
mods/<alias>/rmod.toml         the files of each mod
mods/<alias>/<entry>
mods/<alias>/<schema>          those of its config and components
deps/<name>/...                the same, for mods that only others depend on
config/<alias>.toml            configs
scenes/<name>.toml             scenes
assets/...                     assets
```

and nothing else. A reader must refuse any other file.

- The manifest, lockfile, configs and scenes must be as their author wrote them, comments too.
- Every mod in `[mods]` must be in `mods/`, and every other one that these [depend on](#what-mods-depend-on) in
  `deps/`. No other mod may be there. So running an rpak needs no registry.
- The directory in `deps/` is the mod's own [name](rmod.md#names), as in `deps/@bob/pathfinding/`.
- In the directory of a mod must be exactly the [files of the mod](rmod.md#the-mod-directory).

A reader must check that the mods are those that the manifest means:

- The name of each is the one `[mods]` or its directory in `deps/` says, where it says one, and no two have the
  same.
- The version of each matches the requirement in `[mods]`, if there is one.
- Every mod that one [depends on](rmod.md#dependencies) is there, at a version that will do.
- The content hash of each is the one in the lockfile, if that has the mod. This is not checked for
  mods with a `path`.

Archives come from anyone, so a reader must limit how much one may expand to. Rune's tools take at most
1 GiB, with the headers.

An archive should be called `<name>-<version>.rpak`, or `<scope>-<name>-<version>.rpak` for a name in a
scope. Two projects can get the same file name that way: what an rpak is comes from its manifest, never
from its file name.

## Running one

A runtime runs an rpak only if the project and every mod in it [work with it](rmod.md#runtimes).

To run one from a directory, it is unpacked with the manifest and lockfile named as the runtime names
them, and the mods in `mods/<alias>/` and `deps/<name>/`.

What mods can call, and which other assets can be loaded, is up to each runtime and version of it, and is not
part of this format.

## Not settled

- **A version of the format.** Nothing in a manifest says which version of this it follows, and an older
  reader ignores a table it does not know at the top level.
- **Names of runtimes**: who makes sure that two do not take the same one.
- **Names that some systems do not allow**, such as `con`, or one with a `?`, on Windows, and names that differ
  only in how Unicode writes a letter, such as `ö`. Rune's tools do not refuse them, but such an rpak may not
  be unpacked everywhere.
