# Changelog of the runtime

The Rune version: `runeengine`, `bevy_rune`, `runeengine_mod_host` and the runtime executable, `rune-rt`. Kept by the
rules of [Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `runeengine` and `bevy_rune` build for browsers (`wasm32-unknown-unknown`). `Rune::with_dir_reader` reads
  assets and mods from elsewhere than the file system, and `Rune::app` gives the app before it runs.
- `runeengine_mod_host`, a crate that loads and runs mods, natively and in browsers. The runtime does not depend on
  wasvy any more.
- Mods get the config that the project gives them, also in `setup`. In the library, it is `ModSource::config`.
- Mods can give components assets by path: `{ "image": { "Path": "player.png" } }` is a `Sprite` with
  that image.
- `rmod:transform`, a component, and `rmod:time`, a resource, that mods can use without depending on Bevy.
- Mods can load images ahead, and read files in the assets of the project.
- Mods can write and read events, also those of other mods.
- What a scene joins a signal of a mod to is told to do its action, in the next frame.
- Mods can make resources of their own, and read and change those of Bevy that are registered for reflection.
- The entities that a project places in its scene `main` are there before any mod is loaded, with the components of
  mods as JSON under `rmod:component/<the mod's own name>/<component>`. In the library, it is `Scenes`.
- An entity with the component `rune:scene` has what is in the scene that it names, as children. Mods can spawn, find and
  change it, such as to go to the next level.
- The features `render2d`, `render3d`, `window`, `input`, `audio`, `ui` and `web` of `runeengine` and `bevy_rune`. So
  the runtime has 3D, gamepads, sound and Bevy's UI too, and reads KTX2 and HDR images.
- The runtime says in its `toolchain.toml` what mods can require of it.

### Changed

- Breaking: all features of `runeengine` and `bevy_rune` but `dev` are on by default. `render` has only what 2D and 3D
  share, and the formats of images, which were `image_formats`. That is gone. For a window, turn on `window`, and for
  sprites and text `render2d`.
- Breaking: the interface of mods is Rune's own, `rmod:api`, and no longer that of wasvy. Every mod has to be changed,
  and built again. Those in Rust use the library `runeengine_mod`. Types of Bevy are called `rune:bevy/<type path>`,
  and mods cannot call methods of components any more.
- Breaking: mods have no network any more, as they never had files. They could connect to anything.
- Mods go through queries with thousands of results a little faster: a system that changes 5000 `Transform`s
  takes about a tenth less time.
- Mods can ask for components of Bevy that no entity has had yet. This was an error.
- Breaking: `ModSource` has a new field, `config`, and `RunOptions` one, `scenes`.

### Fixed

- With `--minimal`, a project that shows an image ends with an error that says so, and no longer with a panic. In the
  library, it is `RunError::ImageInMinimal`.
- Mods can use Bevy's components, such as `Transform`, and text without a font of its own is drawn.
- Warnings and errors, such as those of mods, are shown when a project runs in a window. `RUST_LOG`
  shows more.

### Removed

- Debug builds no longer serve Bevy's remote protocol over HTTP, also with the feature `dev`. It was for the CLI of
  wasvy.
- Archives for macOS, for now: 0.0.2 stays the newest runtime there.

## 0.0.2 - 2026-12-26

### Added

- First runtime released, for `rune toolchain install`.

## 0.0.1 - 2026-12-26

### Added

- First version of `runeengine` and `bevy_rune` on crates.io. It has no runtime.
