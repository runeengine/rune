# Changelog of `runeengine_rmod`

`rmod`: the rmod package format. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `Package::from_mod_dir` reads mods whose `rmod.toml` takes its version from a `Cargo.toml` or
  `package.json`, and writes the version itself into the package.
- `inherit_version`, from `runeengine_rmod_manifest`.
- The format of rmods: names can have a scope (`@alice/physics`), and so can the mods in
  `[dependencies]`. Earlier versions cannot read such rmods.
- `ScopedRequirement`, `split_scope`, `is_valid_scope`, `is_valid_bare_name` and `invalid_alias`,
  from `runeengine_rmod_manifest`.
- The format of rmods: `[compat]` can name any runtimes, each with a version requirement, and
  `[runtime.<name>]` has settings for one. Earlier versions cannot read such rmods.
- The format of rmods: `[config]` in `rmod.toml` names a JSON Schema, which is in the archive and in
  the content hash. Mods without one keep their hash. Earlier versions cannot read such rmods.
- The format of rmods: `[components.<name>]` in `rmod.toml` names a component that others can give entities, with a
  JSON Schema as that of a config. Earlier versions cannot read such rmods.
- The format of rmods: a component can have `signals` and `actions`, and a mod `actions`, which projects join. Earlier versions cannot
  read such rmods. `SignalInfo` and `ActionInfo` are from `runeengine_rmod_manifest`.
- `Package::component_schemas`, and `ComponentInfo` and `SchemaOf` from `runeengine_rmod_manifest`.
- `Package::from_files`, `Package::files` and `Package::config_schema`, and `ConfigInfo` from
  `runeengine_rmod_manifest`.
- The feature `config`, with `Package::check_schemas`, and `ConfigSchema`, which checks configs. Both are
  given the `Keywords` of a runtime.
- The format of rmods: `x-rmod-asset` in a schema, for strings that are assets of the project. `ASSET_KEYWORD`,
  `ASSET_IMAGE` and `ASSET_FILE`.
- `check_path`, `NotForRuntime`, `RuntimeTables` and `is_valid_runtime_name`, from `runeengine_rmod_manifest`.
- The format of rmods: a mod can write in the configs of those it depends on. Earlier versions cannot read
  such rmods.
- `Configs`, which puts together the configs of a project's mods and says where each item is from, with `Origin`,
  `Writer` and `PassError`.
- With the feature `config`: `ConfigSchema::check_bound`, `ConfigSchema::check_dependency`, and what a
  `ConfigError` is about. `Package::check_schemas` refuses a mod that passes on an item it does not have.
- `Dependency`, `Item`, `item_key` and `config_to_json`, from `runeengine_rmod_manifest`.
- With the feature `config`: `outline`, which says what a config can have by its schema, as an `Outline`, and
  `check_config_schema`.
- The format of rmods: `x-rmod-project-only` in the schema of a config, for items that only the project decides.
  Other keywords that start with `x-rmod-` are refused. Earlier versions ignore them all.
- `Configs::check_project_only`, `PassError::ProjectOnly`, and with the feature `config`
  `ConfigSchema::project_only`.
- With the feature `config`: `check_component_schema`, and `embed`, which puts a schema in a larger one.

### Changed

- Breaking: `Error::MissingSchema` and `Error::InvalidSchema` are new, and have to be
  handled where errors are matched exhaustively.
- Breaking: `Compat::versions("rune")` replaces `Compat::rune`. It fails for what is only for other
  runtimes.
- Paths with `\`, `:` or empty parts are refused, in archives and as `entry`.
- `is_valid_name` accepts names with a scope, which are two directories deep as a path.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
