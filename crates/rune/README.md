# rune (`runeengine`)

The Rune runtime: a Bevy-based game runtime that loads mods and assets from a project
directory and runs them. The package is named `runeengine`; the library is imported as `rune`.

## Usage

```rust
use rune::{RunOptions, Rune};

let options = RunOptions {
    project_dir: "path/to/project".into(), // assets are loaded from `<project_dir>/assets`
    ..Default::default()
};
Rune::new().with_options(options).run()?;
```

Relative project paths are resolved against the current directory. `RunOptions` also selects
headless (`minimal`) and debug modes, holds the project's own arguments (`args`, the
`ProjectArgs` resource), and its mods (`mods`, `ModSource`s, loaded in order), each with its
config (`ModConfig`), if it takes one, and the project's `scenes`, of which the entities in `main` are there
before any mod is loaded.

The library resolves no mods and reads only that `rune.toml` exists: whoever runs a project
resolves its mods first, and reads and checks their configs and the scenes, as the `rune` front does (with scribe)
before starting `rune-rt`.

The Bevy setup itself lives in [`bevy_rune`](https://github.com/runeengine/rune/tree/main/crates/bevy_rune); this crate turns run options into
that plugin and starts the app.

## In a browser

It builds for `wasm32-unknown-unknown` too. There is no file system there, so `with_dir_reader`
says what reads the assets directory and each mod's, and `with_canvas` what to draw in. Mods have to be
compiled for the browser first, and take JavaScript next to the app's: see
[`mod_host`](https://github.com/runeengine/rune/tree/main/crates/mod_host).

```rust
Rune::new()
    .with_options(options)
    .with_dir_reader(|dir| Box::new(reader_of(dir)))
    .with_canvas("#game")
    .run()?;
```

The [web prototype](https://github.com/runeengine/rune/blob/main/docs/design/web.md) does this. With a
reader, whether the project and its mods are there is not checked first.

## Examples

- `minimal_run`: runs a project in
  [`examples/projects`](https://github.com/runeengine/rune/tree/main/examples/projects) of the
  repository, chosen by name (default `hello_world`). `--minimal` runs headless and `--debug` turns on debug mode.

  `hello_world` loads the local mod in `examples/mods/minimal_mod`, resolved by the example with
  scribe, as the front does. Build its component first (the `.wasm` is not committed):

  ```sh
  cargo xtask build-mod
  cargo run -p runeengine --example minimal_run
  cargo run -p runeengine --example minimal_run -- hello_world --minimal
  ```

## Features

`render`, `render2d`, `render3d`, `window`, `input`, `audio`, `ui` and `web`, all on by default, and `dev`, which is
off, forward to the features of the same name in `bevy_rune`.
