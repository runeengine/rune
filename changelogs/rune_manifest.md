# Changelog of `runeengine_manifest`

`rune_manifest`: reading `rune.toml` and `rune.lock`. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- The format of `rune.toml`: `physics = "@alice/physics@1.2"` is a mod in a scope, under the alias
  `physics`. Earlier versions cannot read it.
- The format of `rune.lock`: names can have a scope. Earlier versions cannot read it with such a
  name. Its version is still 1, as files without one are the same.
- `ModDependency::name`, a mod's own name.

### Changed

- Breaking: the new variant `ModDependency::Scoped` has to be handled where it is matched
  exhaustively.
- Keys of `[mods]` that are not lowercase letters, digits, `_` and `-` are refused here, as is the
  same mod under two aliases.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
