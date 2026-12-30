# Writing a mod

Mods are written in Rust for now, with [wasvy](https://github.com/wasvy-org/wasvy). Besides
[`rune`](installing.md), this takes [Rust](https://rustup.rs) and its target for WebAssembly
components:

```sh
rustup target add wasm32-wasip2
```

## Starting one

In the directory of a [project](starting-a-project.md):

```sh
rune scribe new mods/my_mod
```

It makes a mod that logs a message and spawns an entity when it is loaded:

- `rmod.toml`, which describes the mod: its name, its version and the Rune versions it works with.
- `Cargo.toml` and `src/lib.rs`, the crate it is built from.
- `wit/world.wit`, which names the systems the mod exports, and `wit/deps`, the interfaces of
  wasvy.

The mod is named as its directory, or by `--name`. Names have only lowercase letters, digits, `_`
and `-`. To start a mod in a directory that is there, use `rune scribe init` in it: it keeps the
files that are there.

## Building and running it

Name the mod in the project's `rune.toml`, and run the project:

```toml
[mods]
my_mod = { path = "mods/my_mod" }
```

```sh
rune run
```

`rune run` builds the crate and puts the component where `rmod.toml` says,
`mods/my_mod/my_mod.wasm`. After a change, just run the project again. `rune pack` builds mods
too.

With `--no-build`, both use the component that is there. To only build the mod:

```sh
rune scribe build mods/my_mod
```

If the mod does not work with the Rune versions of the project, `rune run` says so: `rune` in the
project's `rune.toml` and in the mod's `rmod.toml` have to agree.
