# Changelog of `runeengine_rpak`

`rpak`: the rpak package format. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- Building, reading, checking and unpacking rpaks. The format is a draft. Mods are kept by the
  aliases the manifest gives them. In an rpak, the manifest and lockfile are `rpak.toml` and
  `rpak.lock`, whatever runtime it is for.
- The schemas that mods have for their configs are in rpaks, next to the entries.
- The configs a project gives its mods, `config/<alias>.toml`: `Package::with_configs`,
  `Package::configs`, `read_configs`, `config_path` and `config_to_json`, which makes the JSON
  that a mod gets.
- The scenes of a project, `scenes/<name>.toml`: `Package::with_scenes`, `Package::scenes`, `read_scenes` and
  `scene_path`, and `Scene`, `Entity`, `Components`, `When`, `Action` and `PartOfMod` from `runeengine_rpak_manifest`. A name that a scene cannot have is an
  `Error::Scene`.
- Mods that only others depend on, in `deps/<name>/`. They have no alias: `Package::new` and
  `Package::from_project_dir` take `None` for them, and `Package::mods` gives it.
- `ProjectFiles`, what a runtime calls the manifest and lockfile in a project directory.
- `.rpakignore`, which leaves assets out, and `list_assets`, which says what is left.
- Assets whose paths not every system can have, such as two that differ only in case, are refused, with
  `Error::Asset`.
