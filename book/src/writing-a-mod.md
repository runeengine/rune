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
too. The version in `Cargo.toml` has to be the one in `rmod.toml`, or be left out.

With `--no-build`, both use the component that is there. To only build the mod:

```sh
rune scribe build mods/my_mod
```

To write the version only once, have `rmod.toml` take it from `Cargo.toml`, or from a
`package.json`. Mods are published with the version itself:

```toml
[mod]
version = { from = "Cargo.toml" }
```

If the mod does not work with the Rune versions of the project, `rune run` says so: `rune` in
`[compat]` of the project's `rune.toml` and of the mod's `rmod.toml` have to agree.
