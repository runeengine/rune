# Changelog of `runeengine_rmod`

`rmod`: the rmod package format. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `Package::from_mod_dir` reads mods whose `rmod.toml` takes its version from a `Cargo.toml` or
  `package.json`, and writes the version itself into the package.
- `inherit_version`, from `runeengine_rmod_manifest`.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
