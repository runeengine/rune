# Examples

Projects to run, and mods to start from. In a clone [set up](../CONTRIBUTING.md#setting-up-a-clone)
with `cargo xtask setup`:

```sh
rune run examples/projects/hello_world
```

Examples of the Rust API of a crate are in `examples` of that crate instead.

## Projects

- [`hello_world`](projects/hello_world): the smallest project with a mod, `minimal_mod` of the mods
  here. Tests use it too.
- [`hello_web`](projects/hello_web): texts that a mod of its own, `spinner`, turns, and
  images. `scenes/main.toml` places the texts and another scene with one image, and joins a signal of one text to an
  action of the other, and
  `config/spinner.toml` says how fast texts turn, and which image the mod shows. The
  [web prototype](../docs/design/web.md) runs it in a browser.

## Mods

- [`minimal_mod`](mods/minimal_mod): logs a message and spawns an entity when it is loaded.

Here are mods that stand on their own, or that several projects use, by a `path` such as
`../../mods/minimal_mod`. A mod that is only for one project is in `mods` of that project, which
then goes wherever that is copied to.

Each is a mod directory, with its `rmod.toml`, and also the crate the mod is built from, written
with [`rune_mod`](../crates/rune_mod), which they take from this clone. To copy one elsewhere, take the `path` of
`rune_mod` out of its `Cargo.toml`. `rune` reads only `rmod.toml` and the files
it names, so the source is not packed with a project.

The crates are not members of the workspace: each has its own `Cargo.lock`. Their components
(`.wasm`) are not committed. `cargo xtask setup` builds them, and after a change:

```sh
cargo xtask build-mod                             # every mod, those of projects too
cargo xtask build-mod examples/mods/minimal_mod   # or only some
```

The component is named after the crate, so `mod.entry` in `rmod.toml` has to be
`<crate name>.wasm`.
