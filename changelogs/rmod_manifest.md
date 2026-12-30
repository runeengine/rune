# Changelog of `runeengine_rmod_manifest`

`rmod_manifest`: reading `rmod.toml`. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- The format of `rmod.toml`: in a mod directory, `version = { from = "Cargo.toml" }`, or
  `"package.json"`, takes the version from there. Earlier versions cannot read it. The format of
  rmods is the same.
- `inherit_version`, which puts that version into the manifest.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
