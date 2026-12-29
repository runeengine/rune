# bevy_rune

The Bevy plugin behind the Rune runtime. [`rune`](https://github.com/runeengine/rune/tree/main/crates/rune) builds a `RunePlugin` from its run
options and adds it to a Bevy `App`.

## What `RunePlugin` sets up

- **Normal mode**: Bevy's `DefaultPlugins`, loading assets from the absolute directory given to
  `RunePluginBuilder::asset_dir`.
- **Minimal mode**: no Bevy plugins; the app that adds `RunePlugin` provides what it needs.
- **Mod loading**: wasvy's `ModLoaderPlugin`.
- `debug` is accepted but does nothing yet.

```rust
let plugin = RunePlugin::builder()
    .minimal(false)
    .debug(false)
    .asset_dir(project_dir.join("assets"))
    .build();
```

## In a browser

It builds for `wasm32-unknown-unknown` too, with WebGL 2. Three things differ there:

- Mods have no wasmtime to run in: it adds wasvy's runtime only, and the app adds a plugin that
  loads mods, such as the `wasvy_jco` crate of
  the [web prototype](https://github.com/runeengine/rune/blob/main/docs/design/web.md).
- There is no file system: `RunePluginBuilder::dir_reader` gives the readers of the assets
  directory and of each mod's. It works natively as well.
- `RunePluginBuilder::canvas` says which canvas to draw in (with `render`).

## Features

None are on by default. Assets, logging (warnings and errors, unless `RUST_LOG` says otherwise) and
what mods need to use Bevy's components are always on.

- `dev`: Bevy's debugging aids (`debug`, `track_location`, `bevy_dev_tools`).
- `render`: a window and 2D rendering (window, winit with X11 and Wayland, render, core
  pipeline, camera, sprites, text and a default font).
- `image_formats`: PNG, BMP, GIF, JPEG and WebP.

Dynamic linking of Bevy, for faster rebuilds, is not a feature: turn it on per command for a
package that depends on `bevy` directly, such as this one or `runeengine`:

```sh
cargo run -p runeengine --example minimal_run --features bevy/dynamic_linking
```

It does not work on Windows, where `bevy_dylib` exports more symbols than a DLL can hold
(65535) and fails to link.
