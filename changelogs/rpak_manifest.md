# Changelog of `runeengine_rpak_manifest`

`rpak_manifest`: reading the manifests and lockfiles of projects. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- First version, with what `runeengine_manifest` had of the formats, for any runtime.
- `Scene`, which reads the entities that a project places, with `Entity` and `Components`. An entity can have another
  scene in it, and `on` joins the signals of its components to actions.
