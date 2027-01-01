# Changelog of `runeengine_mod`

`rune_mod`: the library for mods written in Rust. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- Systems of plain functions, with `Commands`, `Query`, `Res`, `ResMut`, `EventReader`, `EventWriter` and `Config`, for
  version 0.1.0 of the interface `rmod:api`.
- `Query::get`, what a query gives of one entity, such as that of an event.
- `assets`, which loads assets ahead and reads files.
- `Transform` and `Time`, which every runtime has.
