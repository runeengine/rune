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
- The format of `rune.toml`: `[compat]` has the runtimes a project works with, `[runtime.<name>]`
  settings for one, and `title` in `[project]` what people see. Every value in `[compat]` has to be a
  version requirement. Earlier versions ignore all three.
- `Manifest::compat`, `Manifest::runtime`, `Project::title`,
  `Project::display_name`, `check_top_level`, `invalid_name` and `Error::NotForRuntime`.
- `mod_ids`, what the runtime calls each mod of a project.
- What the formats of mods and projects have for Rune: `RUNTIME_NAME`, `CONFIG_KEYWORDS`,
  `PROJECT_FILES`, `project_versions`, `rune_versions` and `check_asset`.
- `COMPONENTS`, the components that Rune has for scenes, with their schemas, and `component_name` and
  `scenes_to_json`, what the runtime gets of scenes. `Scene`, from `runeengine_rpak_manifest`.
- `Feature`, `Features`, `required_features` and `scene_features`: what mods, by `requires` in `[runtime.rune]` of
  `rmod.toml`, and scenes require of the runtime. `check_runtime_table` checks that table before a mod is published,
  and `undeclared_features` guesses what it leaves out.

### Changed

- Breaking: the types of the manifest and lockfile are those of `runeengine_rpak_manifest`, which
  knows no runtime. `read_manifest`, `read_lockfile` and `write_lockfile` replace
  `Manifest::from_project_dir`, `Lockfile::from_project_dir` and `Lockfile::write_to_project_dir`.
- The first line of `rune.lock`, a comment, no longer names scribe and `rune.toml`.
- Breaking: names of projects are written as those of mods, and can have a scope
  (`@alice/my_game`). Others are refused.
- Breaking: the new variant of `Error` has to be handled where it is matched exhaustively.
- Breaking: the new variant `ModDependency::Scoped` has to be handled where it is matched
  exhaustively.
- Keys of `[mods]` that are not lowercase letters, digits, `_` and `-` are refused here, as is the
  same mod under two aliases.

### Removed

- Breaking: `Project::rune`, and `rune` in `[project]`, which is ignored: `[compat]` has it.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
