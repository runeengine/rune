# Changelog of the runtime

The Rune version: `runeengine`, `bevy_rune` and the runtime executable, `rune-rt`. Kept by the
rules of [Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `bevy_rune` builds for browsers (`wasm32-unknown-unknown`), without a loader of mods: the app adds
  it. `RunePluginBuilder::dir_reader` reads assets and mods from elsewhere than the file system.

### Removed

- Archives for macOS, for now: 0.0.2 stays the newest runtime there.

## 0.0.2 - 2026-12-26

### Added

- First runtime released, for `rune toolchain install`.

## 0.0.1 - 2026-12-26

### Added

- First version of `runeengine` and `bevy_rune` on crates.io. It has no runtime.
