# Running a project

`rune run` runs the project in a directory, by default the current one:

```sh
rune run path/to/project
```

It downloads the mods that are missing, builds the project's own that are
[written in Rust](writing-a-mod.md), picks the newest installed runtime the project works with, and
starts it. With `--offline`, nothing is downloaded, and with `--no-build`, nothing is built.

Building a mod runs code that comes with it, such as a `build.rs`, on your machine and not inside
the runtime, as `cargo build` does. For a project you do not trust, use `--no-build`.

## Checking a project

`rune check` does all that `rune run` does before the project starts, and then says everything it found wrong with the
mods, configs and scenes:

```sh
rune check path/to/project
```

It exits with 1 if there is something, so it can be used in CI too. Mods are downloaded and built as by `rune run`, but no
runtime is: what the mods require of one is only checked if one that the project works with is installed.

Programs and coding agents can have the result as data, with `--format json` or `--format toon`.
[TOON](https://github.com/toon-format/toon) says the same as JSON in fewer tokens. `rune toolchain list`,
`rune rpak list`, `rune rpak inspect`, `rune config show`, `rune scribe search` and `rune scribe store list` take it as well.
What they print may still change until the runtime is 1.0.0.

## `rune.toml`

Every project has a `rune.toml` at its root:

```toml
[project]
name = "hello_world"
version = "0.1.0"

[compat]
rune = "0.0.2"                              # Rune versions it runs with

[mods]
minimal_mod = { path = "mods/minimal_mod" } # a local mod
```

`name` can have lowercase letters, digits, `_` and `-`, and a scope before it, as in
`@alice/hello_world`. What people see goes in `title`, which can have any characters:

```toml
[project]
name = "hello_world"
title = "Hello, world!"
```

A mod is given either by `path`, relative to `rune.toml`, or by its name and a version
requirement, such as `physics = "@alice/physics@1.2"`, to get it from a registry. Mods in a
registry are in a scope, here `@alice`. What comes before the `=` is an alias, the project's own
name for the mod.

Mods can need other mods. Those need not be in `rune.toml`: `rune run` finds versions that fit together, and
puts them in the packed project too. Name one there if you want to configure it or choose its version.

## Configs of mods

Some mods can be configured. The values go in `config/<alias>.toml`, where the alias is what
`rune.toml` calls the mod. This writes one to start from, with every value the mod takes as a comment:

```sh
rune config new physics
```

Remove the `#` before a value to write it:

```toml
# config/physics.toml
gravity = 9.8
```

Where a mod takes an image or another file, write its path inside `assets`, as in
`background = "img/sky.png"`.

Which values there are is in the mod's JSON Schema, which `[config]` in its `rmod.toml` names.
`rune run` and `rune pack` check the file by it before anything starts, and say what is wrong. Without a
file, the mod uses its own values, unless it requires one. Text editors with support for TOML, such as Taplo
(Even Better TOML) and Tombi, complete and check it too, by its first line, `#:schema`. It names a copy of the
schema in `.rune`, which `rune run` keeps up to date and Git ignores. Everyone who has the packed project can
read these files, so put no secrets there.

Mods can write in the configs of those they need, too. To see what each gets, and which file or mod every value is
from:

```sh
rune config show
```

## `rune.lock`

`rune run` writes the exact version of every mod from a registry, also of those that other mods need, to
`rune.lock`. Commit it with
the project, so that every machine gets the same mods.

## An example

The Rune repository has a small project, `hello_world`, whose mod logs a message and spawns an
entity. In a clone
[set up](https://github.com/runeengine/rune/blob/main/CONTRIBUTING.md#setting-up-a-clone) with
`cargo xtask setup`, which also builds the mod:

```sh
rune run examples/projects/hello_world
```

Its mod is not in the project, but in `examples/mods`. [`examples`](https://github.com/runeengine/rune/tree/main/examples) has more.
