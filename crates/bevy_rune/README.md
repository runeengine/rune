# bevy_rune

The Bevy plugin behind the Rune runtime. [`rune`](https://github.com/runeengine/rune/tree/main/crates/rune) builds a `RunePlugin` from its run
options and adds it to a Bevy `App`.

## What `RunePlugin` sets up

- **Normal mode**: Bevy's `DefaultPlugins`, loading assets from the absolute directory given to
  `RunePluginBuilder::asset_dir`.
- **Minimal mode**: no Bevy plugins; the app that adds `RunePlugin` provides what it needs.
- **Mods**: the `ModHostPlugin` of
  [`mod_host`](https://github.com/runeengine/rune/tree/main/crates/mod_host), which loads and runs them.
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

- Mods are run by the browser's own engine, which takes JavaScript next to the app's: see
  [`mod_host`](https://github.com/runeengine/rune/tree/main/crates/mod_host).
- There is no file system: `RunePluginBuilder::dir_reader` gives the readers of the assets
  directory and of each mod's. It works natively as well.
- `RunePluginBuilder::canvas` says which canvas to draw in (with `window`).

## Features

All but `dev` are on by default. Assets, states, logging (warnings and errors, unless `RUST_LOG` says
otherwise) and what mods need to use Bevy's components are always on.

- `dev`: Bevy's debugging aids (`debug`, `track_location`, `bevy_dev_tools`).
- `render`: what drawing in 2D and 3D share, and images (PNG, JPEG, WebP, BMP, GIF, KTX2 and HDR).
- `render2d`: sprites and text, with a default font. Turns on `render`.
- `render3d`: meshes, lights and glTF. Turns on `render`.
- `window`: a window, with X11 and Wayland on Linux. Without it, a loop runs the schedule.
- `input`: gamepads, keyboard, mouse and touch.
- `audio`: sound, from Ogg Vorbis, MP3, WAV and FLAC.
- `ui`: Bevy's UI. Turns on `render2d`.
- `web`: what browsers need, with WebGL 2. Elsewhere it does nothing.

But for `web`, these are [what mods can require](https://github.com/runeengine/rune/blob/main/docs/design/mod-requires.md).

Dynamic linking of Bevy, for faster rebuilds, is not a feature: turn it on per command for a
package that depends on `bevy` directly, such as this one or `runeengine`:

```sh
cargo run -p runeengine --example minimal_run --features bevy/dynamic_linking
```

It does not work on Windows, where `bevy_dylib` exports more symbols than a DLL can hold
(65535) and fails to link.
