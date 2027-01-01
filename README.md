# Rune

A moddable engine for games and interactive apps, built on [Bevy](https://bevy.org) with
WebAssembly mods.

**Buildless game development: compose mods, not builds.**

Making a game with Rune is choosing mods and putting them together, with no build of the game
itself. Whoever writes a mod builds it, once, for every game that uses it. A game has its own
code only where a mod asks for some.

A Rune project is a directory with a `rune.toml`, which names the mods it is made of. Mods are
WebAssembly components, so they can be shared, versioned and combined without rebuilding the
engine. The `rune` command downloads the mods a project needs, picks a runtime it works with,
and starts it.

> **Early development.** Until the Rune runtime is 1.0.0, backward compatibility is not supported:
> breaking changes go on in all code, documentation and database schemas. Mods made for an older
> runtime may stop working too.
> See [what works](#what-works) before building on it.

## Installing

Install the `rune` command. On Linux:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://dist.runeengine.org/install.sh | sh
```

On Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://dist.runeengine.org/install.ps1 | iex"
```

It is installed in `~/.rune/bin`, which is added to `PATH`: open a new terminal to use it.

To build it from source instead, as is needed on macOS for now, with
[Rust](https://rustup.rs/) 1.100 or newer:

```sh
cargo install --locked --git https://github.com/runeengine/rune runeengine_cli
```

Then install a runtime, the part that runs projects. It is downloaded ready to run, and its
signature is checked:

```sh
rune toolchain install 0.0
```

Runtimes are built for:

| Platform | Architecture | Oldest supported |
|---|---|---|
| Windows | x64, Arm | Windows 11 26H2 |
| macOS | Apple silicon | macOS 27 |
| Linux | x64, Arm | glibc 2.43 (Fedora 44, Ubuntu 26.04) |

New versions of the runtime and of `rune` are not built for macOS for now: 0.0.2 is the newest
runtime there.

## Starting a project

```sh
rune new my_game
```

This makes the directory `my_game`, with a `rune.toml` that has no mods yet. `rune init` does the
same in a directory that is there.

To start from a project that works, with a mod written in Rust, copy a
[template](https://github.com/runeengine/templates):

```sh
rune new my_game --template runeengine/templates/2d
```

## Running a project

This repository has a small project, `hello_world`, whose mod logs a message and spawns an
entity. In a clone [set up](CONTRIBUTING.md#setting-up-a-clone) with `cargo xtask setup`, which
also builds the mod:

```sh
rune run examples/projects/hello_world
```

Its mod is not in the project, but in `examples/mods`. [`examples`](examples/README.md) has more.

A project's `rune.toml` looks like this:

```toml
[project]
name = "hello_world"
version = "0.1.0"

[compat]
rune = "0.0.2"                              # Rune versions it runs with

[mods]
minimal_mod = { path = "mods/minimal_mod" } # a local mod
```

- [`rune_cli`](crates/rune_cli): every command of `rune`.
- [The rpak format](docs/spec/rpak.md): what a project is made of, with `rune.toml` and `rune.lock`.
- [The rmod format](docs/spec/rmod.md): what a mod is made of. There are [examples](examples/README.md) of mods.

## What works

- Starting projects, with `rune new` and `rune init`.
- Starting mods in Rust, with `rune scribe new` and `rune scribe init`, and building them, with
  `rune scribe build`.
- Running projects, in a window or headless (`--minimal`), with mods from a directory or from
  a registry.
- Several versions of the runtime side by side, picked for each project.
- [scribe](crates/scribe), the package manager for mods, as `rune scribe`.
- [A registry for mods](crates/rmod_registry) that you can host yourself.

- Packing a project into one file, an [rpak](crates/rpak), and running it. The format is a draft.

Not yet: the [registry](crates/rpak_registry) and the [launcher](crates/rpak_launcher) that share and run
rpaks.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) says how to set up a clone, and how branches and commits are
named. The design is in [`docs/design`](docs/design): [the concept](docs/design/concept.md),
[toolchains](docs/design/toolchains.md),
[releasing](docs/design/releasing.md), [running in browsers](docs/design/web.md) and
[use by coding agents](docs/design/agents.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion
in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above,
without any additional terms or conditions.
