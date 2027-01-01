# Changelog of the runtime

The Rune version: `runeengine`, `bevy_rune` and the runtime executable, `rune-rt`. Kept by the
rules of [Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `runeengine` and `bevy_rune` build for browsers (`wasm32-unknown-unknown`), without a loader of
  mods: `Rune::app` gives the app to add one to. `Rune::with_dir_reader` reads assets and mods from
  elsewhere than the file system.
- Mods get the config that the project gives them, as the JSON of a component named
  `rune:config/<the mod's own name>`. In the library, it is `ModConfig`.
- Mods can give components assets by path: `{ "image": { "Path": "player.png" } }` is a `Sprite` with
  that image.
- The entities that a project places in its scene `main` are there before any mod is loaded, with the components of
  mods as JSON under `rune:component/<the mod's own name>/<component>`. In the library, it is `Scenes`.
- An entity with the component `rune:scene` has what is in the scene that it names, as children. Mods can spawn, find and
  change it, such as to go to the next level.
- The features `render2d`, `render3d`, `window`, `input`, `audio`, `ui` and `web` of `runeengine` and `bevy_rune`. So
  the runtime has 3D, gamepads, sound and Bevy's UI too, and reads KTX2 and HDR images.
- The runtime says in its `toolchain.toml` what mods can require of it.

### Changed

- Breaking: all features of `runeengine` and `bevy_rune` but `dev` are on by default. `render` has only what 2D and 3D
  share, and the formats of images, which were `image_formats`. That is gone. For a window, turn on `window`, and for
  sprites and text `render2d`.
- Breaking: `ModSource` has a new field, `config`, and `RunOptions` one, `scenes`.

### Fixed

- With `--minimal`, a project that shows an image ends with an error that says so, and no longer with a panic. In the
  library, it is `RunError::ImageInMinimal`.
- Mods can use Bevy's components, such as `Transform`, and text without a font of its own is drawn.
- Warnings and errors, such as those of mods, are shown when a project runs in a window. `RUST_LOG`
  shows more.

### Removed

- Archives for macOS, for now: 0.0.2 stays the newest runtime there.

## 0.0.2 - 2026-12-26

### Added

- First runtime released, for `rune toolchain install`.

## 0.0.1 - 2026-12-26

### Added

- First version of `runeengine` and `bevy_rune` on crates.io. It has no runtime.
