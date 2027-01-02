# The rmod format

Status: draft. Until the Rune runtime is 1.0.0, it can change without notice, and old forms
are not supported.

An rmod is a packaged mod: a WebAssembly component, with a manifest that says what it is. This says what
an rmod has to be, for whoever writes a mod or a tool that makes or reads them. It is for any runtime
that runs mods. Why it is so is in the [design documents](../design).

The "r" stands for *runtime*: an rmod is a mod that a runtime loads. Rune is one such runtime.

"Must", "must not", "should" and "may" are meant as in
[RFC 2119](https://www.rfc-editor.org/rfc/rfc2119). A reader must refuse what breaks a "must", unless
it says otherwise here.

- [The mod directory](#the-mod-directory)
- [The manifest](#the-manifest)
- [Names](#names), [versions](#versions), [runtimes](#runtimes)
- [Config schemas](#config-schemas), [schemas of components](#schemas-of-components)
- [Archives](#archives)
- [The content hash](#the-content-hash)
- [Not settled](#not-settled)

## The mod directory

A mod is a directory with

- `rmod.toml`, the [manifest](#the-manifest);
- the entry, a WebAssembly component, which the manifest names;
- the [schema of its config](#config-schemas), if the manifest names one;
- the [schemas of its components](#schemas-of-components), for those that the manifest names.

These are **the files of the mod**. The directory may have others, such as source code. They are not part
of the mod, and are neither packaged nor hashed.

## The manifest

`rmod.toml` is [TOML](https://toml.io) in UTF-8:

```toml
[mod]
name = "@alice/enemies"
version = "0.1.0"
description = "Enemies that find their way"   # optional
entry = "enemies.wasm"

[compat]                                      # optional
rune = "0.3"

[runtime.rune]                                # optional
requires = ["render2d"]

[config]                                      # optional
schema = "config.schema.json"

[components.enemy]                            # optional
schema = "enemy.schema.json"
signals.died = {}                             # optional
actions.hit = { description = "Hurts it" }    # optional

[actions.alert]                               # optional
description = "All enemies look for the player"

[dependencies]                                # optional
pathfinding = "@bob/pathfinding@1.2"
ui = "0.3"

[dependencies.grid]                           # the same as a table, with a config
package = "@bob/grid"
version = "1"
config = { size = 32 }
bind = { color = "grid_color" }
```

A table or key that is not described here must be refused, except inside `[runtime.<name>]`.

For text editors there is a [JSON Schema](../../crates/rmod_manifest/rmod.schema.json) of this file, at
<https://dist.runeengine.org/schemas/rmod.schema.json>. It cannot say all that is said here, which is what counts.

### `[mod]`

| Key | | |
|---|---|---|
| `name` | Required | The mod's [name](#names) |
| `version` | Required | Its [version](#versions) |
| `description` | Optional | Text for people |
| `entry` | Required | [Path](#paths) of the component to run |

### `[compat]` and `[runtime.<name>]`

See [runtimes](#runtimes).

### `[config]`

Says that the mod takes a config, which the project it is in and mods that depend on it write. `schema`, which is required, is the
[path](#paths) of its [JSON Schema](#config-schemas).

### `[components.<name>]`

Names a component of the mod that others can give entities, with values for each entity. What the mod itself has on
entities and is for no one else need not be named.

- `<name>` must be a [bare name](#names). A mod may name at most 64.
- `schema`, which is required, is the [path](#paths) of the [JSON Schema](#schemas-of-components) of its values.
- `signals`, which is optional, has what an entity with the component says has happened, such as `pressed` for a button.
- `actions`, which is optional, has what an entity with it can be told to do, such as `open` for a door.

Each key of `signals` and `actions` must be a [bare name](#names), and there may be at most 64 in each. The value is a
table, which may have a `description` for people, and nothing else. They are for projects to join: when this button is
pressed, open that door. In an rpak, [scenes](rpak.md#signals-and-actions) do so.

A component is known by its name and that of the mod. How a mod finds it on entities, and gives it to them, is up
to the runtime. So is how it gives a signal, and learns of an action.

### `[actions.<name>]`

Names something that the mod itself can be told to do, and not one entity, such as `add` for a score. The names and
tables are as those of the `actions` of a component. How the mod learns of it is up to the runtime.

### `[dependencies]`

The mods this one needs. Each key is an alias, which must be a [bare name](#names) and means nothing
outside the file. Each value says which mod it is, and which [versions](#versions) of it
will do:

| Written | The mod |
|---|---|
| `alias = "@scope/name@<requirement>"` | `@scope/name` |
| `name = "<requirement>"` | The one whose own name is `name`, without a scope |
| `alias = { package = "<name>", version = "<requirement>" }` | The one of that name, or `alias` without `package` |

The requirement must not be left out. The same mod must not be named twice.

A project that has this mod has those too, [without naming them](rpak.md#what-mods-depend-on).

#### What a mod writes in their configs

As a table, a dependency may have two more keys. They are for the [config](rpak.md#configs) of that mod, which must
take one.

**`config`** has values that this mod decides, written as in a config file.

**`bind`** passes on what this mod is given itself, so this mod must take a config too. Each item in it is one
of the dependency's config, and its value says which item of this mod's own config it gets:

| Written | Gets |
|---|---|
| `bind = { smooth = true }` | The item at the same place |
| `bind = { max_paths = "limits.paths" }` | The item at that place, which must be another. It is written as a key in TOML |

- Tables only lead to the items in them. Any other value must be refused.
- An item can be a table or a list, which is passed whole.
- The same item may be in both. What is in `config` is then used if the own one has no value. `config` must have
  no value other than a table where `bind` has an item inside.
- `config` must have nothing at or in an item that [only the project decides](#items-that-only-the-project-decides), also
  where `bind` has the item.
- `config` must not name [assets](#assets-in-schemas): only a project has any. `bind` can pass one on.

How the configs of a project are put together is in [the rpak format](rpak.md#what-mods-write-in-configs).

### Paths

`entry` and each `schema` are paths of files, relative to the directory of `rmod.toml`. Each

- must have its parts joined with `/`;
- must not be empty or absolute, or have `.` or `..` as a part;
- must not have an empty part, `\`, `:` or control characters;
- must not be `rmod.toml`, nor have it as its first part, in upper or lower case.

No two may be the same, and none may be a directory of another, also when upper and lower case are taken as
equal.

So a path is written in one way only, and means the same on every system.

### A version from another file

In a mod directory, `version` may instead name a file to take it from:

```toml
[mod]
version = { from = "Cargo.toml" }        # or "package.json"
```

- `from` must be a relative path to a file called `Cargo.toml` or `package.json`. It may lead out of the
  directory, with `..`.
- From a `package.json`, it is `version`.
- From a `Cargo.toml`, it is `package.version`. If that is `{ workspace = true }`, it is
  `workspace.package.version` of the workspace: the one that `package.workspace` names, or else that
  in the file itself, or in the first `Cargo.toml` with a `[workspace]` in the directories above.

Whatever packages a mod must write the version itself in its place. A manifest in an archive must not
name a file.

## Names

A **bare name** is one or more lowercase ASCII letters, digits, `_` and `-`.

A mod's name is a bare name (`pathfinding`), or one in a scope (`@bob/pathfinding`). A **scope** is 1 to
39 lowercase ASCII letters, digits and `-`. It must not start or end with `-`, nor have `--`.

A name in a scope does not prove who made the mod. Registries check that when a mod is published, and
only take mods in a scope.

## Versions

A version is a [semantic version](https://semver.org/spec/v2.0.0.html), such as `1.2.0`.

A requirement says which versions will do. It is written, and means the same, as
[in Cargo](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html): `1.2` allows 1.2.0
up to but not including 2.0.0, and `>=1.2, <1.5` what it says.

## Runtimes

The name of a runtime is one or more ASCII letters, digits, `_` and `-`.

**`[compat]`** says which runtimes a mod works with. Each key is the name of one, and each value a
[requirement](#versions): the versions that will do.

- Any one of them is enough. It works with each that is listed, at those versions.
- Without the table, or with an empty one, it works with every version of every runtime.
- If the table lists others but not a runtime, the mod does not work with it, and that runtime must
  refuse to run it.
- Every value must be a requirement, whichever runtime it is for. A reader must refuse a manifest with one
  that is not. Else a runtime must ignore what is said of others.

**`[runtime.<name>]`** has settings that only that runtime reads.

- Others must ignore what is in it.
- It must not change what the rest of the manifest means.
- It does not say that the runtime works. Only `[compat]` does.

For Rune, the name is `rune`, and there is one setting, `requires`: a list of what the mod cannot do without.

```toml
[runtime.rune]
requires = ["render2d", "input"]
```

| Name | With it comes | |
|---|---|---|
| `render` | | What drawing in 2D and 3D share. It does not say that there is a window |
| `render2d` | `render` | Sprites, `Text2d` and the 2D camera |
| `render3d` | `render` | Meshes, lights and the 3D camera |
| `window` | | A window |
| `input` | | Keyboard, mouse, touch and gamepads |
| `audio` | | Sound |
| `ui` | `render2d` | Bevy's UI |

- It must have only these names. What comes with one may be written too.
- It should have only what the mod itself requires, not what those it depends on do.
- `rune run` must not start a project if one of its mods has another name there, or requires what is not there the way
  it is run.
- Whatever publishes a mod must refuse other names, and anything in `[runtime.rune]` but `requires`, as published
  versions are never replaced. What runs a mod may ignore other settings.

## Config schemas

The schema of a mod's config is [JSON Schema](https://json-schema.org), draft 2020-12, in a file in
UTF-8. How projects write configs, and what the mod gets, is in [the rpak format](rpak.md#configs).

Published versions are never replaced. So whatever publishes a mod must check its schema, and refuse
one that breaks any of this. Whatever checks configs by a schema must do so too. Others that read a mod,
such as a runtime that is given it, need not look into the file.

The schema

- must have `"$schema": "https://json-schema.org/draft/2020-12/schema"` and `"type": "object"` at the top;
- must be valid by the meta-schema of that draft;
- must be at most 256 KiB, and nested at most 64 levels of objects and lists deep;
- must refer only to itself: `$ref` and `$dynamicRef` start with `#`, and lead to something that is
  there. Nothing is ever fetched;
- must have `$id` and `$schema` only at the top;
- must not have the keywords `definitions`, `dependencies`, `$recursiveRef` and `$recursiveAnchor`, of
  older drafts;
- must have at most 256 patterns, counting each `pattern` and each key of `patternProperties`;
- must have only patterns without look-around and backreferences. A checker may refuse one that is very
  large once it is compiled.

The schema must also have every item that [`bind`](#what-a-mod-writes-in-their-configs) passes on. Checkers must
refuse one that it does not name, as far as can be told: they may let pass what depends on keywords such as
`anyOf` or `patternProperties`.

The rules in the list hold for definitions too that nothing refers to. They do not hold for values, such as that of
`default`, which may have fields called as keywords are.

### Items that only the project decides

`"x-rmod-project-only": true` next to what the schema says of an item means that a mod must not choose its value:

```json
"properties": {
  "server_url": { "type": "string", "x-rmod-project-only": true }
}
```

- What is at such an item, and all in it if it is a table or a list, must have been written by the project, in the
  config of this mod or of one that passes it on with `bind`, through as many mods as there are.
- No mod may have a value for it in `config`, nor for an item that is passed on to it. This holds whatever the
  project writes, also for a value that would only be used if it writes none. An empty table is a value here.
- The item may be left out, unless the schema requires it.

The value of the keyword must be `true`. It may only be in a schema that `properties` alone leads to from the top,
such as at `/properties/net/properties/key`, and not at the top itself. In a schema that has it, `$ref` and
`$dynamicRef` must start with `#/$defs/`. So the items are known without a config. An item with the keyword may
have a `$ref` next to it.

What checks a config by its schema must check this too, and so should what publishes a mod, for its direct
dependencies, and what picks the mods of a project.

To add the keyword to an item is a breaking change of a mod.

### Assets in schemas

`x-rmod-asset` says that a string is the path of an asset, which the project chooses:

```json
"background": { "type": "string", "x-rmod-asset": "image" }
```

Its value must be a kind in this table:

| Kind | Files |
|---|---|
| `"image"` | PNG, whose names end in `.png`, and JPEG, in `.jpg` or `.jpeg`. Every runtime that shows images must read these. It may read others, by their own endings |
| `"file"` | Any |

It says nothing of values that are no strings, so a schema should have `"type": "string"` next to it. The
string in a config

- must be the path of a file inside [`assets/`](rpak.md#assets), written as [those in the manifest](#paths), and
  without `#`;
- must end as its kind says, in upper or lower case. What is in the file need not be checked;
- must name a file that is there, in the same case. When an rpak is made, that is one that goes in it.

Tools for a runtime must refuse images that it does not read. Rune reads those whose names end in `.bmp`, `.gif` and
`.webp` too.

All other keywords that start with `x-rmod-` are reserved, and must be refused.

### Keywords of runtimes

Keywords that start with `x-<name>-` are for the runtime called `<name>`: `x-rune-` for Rune.

- The tools of a runtime must refuse those of its own that they do not know.
- They must ignore those of other runtimes, as other keywords they do not know.

Rune has none yet.

## Schemas of components

The schema of a component follows all rules for [those of configs](#config-schemas), but

- must not have `x-rmod-project-only`: no other mod decides what a project puts on its entities;
- shares its limits with the others. The schemas of all components of a mod must be at most 256 KiB together, and
  must have at most 256 patterns together. That of the config is not counted in.

A component without values has a schema without properties. Its value is an empty object.

To take away a component, or to refuse values that it took, is a breaking change of a mod.

## Archives

An archive is a [tar](https://pubs.opengroup.org/onlinepubs/9799919799/utilities/pax.html) file,
compressed as a single member of [gzip](https://www.rfc-editor.org/rfc/rfc1952). It holds exactly the
[files of the mod](#the-mod-directory), at the paths they have in its directory.

- Every entry must be a regular file. Directories and links are refused. The headers that pax and GNU
  tar have for long paths are not entries of their own.
- Paths must be written as [those in the manifest](#paths), but a reader must pass over parts that are `.`,
  as other tools write `./rmod.toml`.
- The same path must not come twice.
- `rmod.toml` must be as its author wrote it, but for a [version from another
  file](#a-version-from-another-file).

A reader must ignore the times, owners and modes of entries. Archives come from anyone, so it must limit
how much one may expand to. Rune's tools take at most 256 MiB, with the headers.

A writer should build the same archive for the same mod: entries sorted by path, with no times or owners.
But compressors differ, so an archive does not identify a mod: [its content hash](#the-content-hash)
does.

An archive should be called `<name>-<version>.rmod`. What it holds comes from its manifest, never from
its file name.

## The content hash

A mod is identified by the SHA-256 of a listing of [its files](#the-mod-directory), as they are in an
archive. So it stays the same however they are archived. The listing has one line for each file, sorted
by the bytes of their paths. A line is

1. the SHA-256 of the file, as 64 lowercase hexadecimal digits,
2. two spaces,
3. the path of the file, with its parts joined with `/`,
4. a line feed (`\n`), also after the last.

The hash is written as 64 lowercase hexadecimal digits.

With GNU coreutils, for a mod whose entry is `ui.wasm`, takes no config and writes its own version:

```sh
sha256sum rmod.toml ui.wasm | LC_ALL=C sort -k 2 | sha256sum
```

To test an implementation: if `rmod.toml` were the one byte `a` and `ui.wasm` the one byte `b`, the
hash would be

```text
c92fb4365ebe7ea441ad1b32313be25d01625b1f928a9969f7c9788a9ec0ad8e
```

## Not settled

- **A version of the format.** Nothing in a manifest says which version of this it follows, so an older
  reader can only refuse what it does not know.
- **Names that some systems do not allow**, such as `con`, or one with a `?`, on Windows. Rune's tools do not
  refuse them, so a mod should not have them.
