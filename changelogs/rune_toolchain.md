# Changelog of `runeengine_toolchain`

`rune_toolchain`: installed runtimes, and picking one for a project. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `write_atomic`, which writes a file whole or not at all.
- Runtimes say in their `toolchain.toml` what mods can require of them: `RUNTIME_FEATURES`.

### Changed

- Breaking: `Toolchain` has a new field, `features`.
- Breaking: `LaunchMod` has new fields, `name` and `config`, for a mod that takes a config. Lists with
  such a mod cannot be read by earlier versions.
- Breaking: `ModList` has a new field, `scenes`, for a project that has any. Lists with it cannot be read by earlier
  versions.

## 0.1.1 - 2026-12-26

### Changed

- Runtimes are downloaded through `dist.runeengine.org`, which redirects to GitHub Releases, so
  that they can move without a new version of the crate.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
