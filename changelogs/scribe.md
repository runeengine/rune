# Changelog of `runeengine_scribe`

`scribe`: the package manager that resolves mods. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `RuneHome::rpaks_dir`, where the front unpacks rpaks.

## 0.2.0 - 2026-12-28

### Added

- The commands `publish`, `yank` (and `yank --undo`), `owner list`, `owner add`,
  `owner remove` and `search`, as variants of `cli::ScribeCommand`.
- `Error::NotPublished`.

### Changed

- Breaking: the new variants of `cli::ScribeCommand` and `Error` have to be handled where they
  are matched exhaustively.
- Needs `runeengine_rmod_client` 0.1.1.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
