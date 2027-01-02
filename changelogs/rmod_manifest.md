# Changelog of `runeengine_rmod_manifest`

`rmod_manifest`: reading `rmod.toml`. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- The format of `rmod.toml`: in a mod directory, `version = { from = "Cargo.toml" }`, or
  `"package.json"`, takes the version from there. Earlier versions cannot read it. The format of
  rmods is the same.
- `inherit_version`, which puts that version into the manifest.
- The format of `rmod.toml`: names can have a scope (`@alice/physics`), and `[dependencies]` can
  name such mods, under aliases (`physics = "@alice/physics@1.2"`). Earlier versions cannot read
  either.
- `ScopedRequirement`, `split_scope`, `is_valid_scope`, `is_valid_bare_name` and `invalid_alias`.
- The format of `rmod.toml`: `[compat]` can name any runtimes, each with a version requirement, and
  `[runtime.<name>]` has settings for one. Earlier versions cannot read either.
- The format of `rmod.toml`: `[config]`, with the path of a JSON Schema in `schema`, says that the mod
  takes a config. Earlier versions cannot read it. `Manifest::config` and `ConfigInfo` have it.
- `Compat::versions`, `Compat::runtimes`, `Compat::is_empty`, `NotForRuntime`, `RuntimeTables`,
  `Manifest::runtime` and `is_valid_runtime_name`. `Compat` can be serialized.
- `check_path`, whether a path can be that of a file in a package.
- The format of `rmod.toml`: a dependency can be a table, with `config` and `bind` for its config. Earlier
  versions cannot read it. `Dependency` and `Item` have it.
- `config_to_json`, `item_key` and `Manifest::requirements`.
- The format of `rmod.toml`: `[components.<name>]`, with the path of a JSON Schema in `schema`, names a component that
  others can give entities. Earlier versions cannot read it. `Manifest::components` and `ComponentInfo` have it.
- The format of `rmod.toml`: a component can have `signals` and `actions`, and a mod `actions`, which projects join. Earlier versions
  cannot read it. `SignalInfo` and `ActionInfo` have them.
- `Manifest::schemas`, every schema a manifest names, with `SchemaOf`.
- `RuntimeTables::get`, what is in the table of a runtime.

### Changed

- Breaking: `Manifest` has new fields, `config` and `components`.
- `entry` cannot have `\`, `:`, or parts that are `.` or empty, so that it is the same path on every
  system. Earlier versions took them.
- An entry cannot be named `rmod.toml` in other case, nor be in a directory of that name.
- Breaking: `Compat::versions("rune")` replaces `Compat::rune`. It fails for what is only for other
  runtimes. No runtime is known by name anymore.
- `is_valid_name` accepts names with a scope, which are two directories deep as a path.
- Breaking: the values of `Manifest::dependencies` are `Dependency`, no longer version requirements.
- `Manifest::dependencies` is keyed by the mods' own names, not by the keys of `[dependencies]`,
  which are now aliases. For bare names they are the same.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
