# Changelog of the front

The `rune` command, `runeengine_cli`. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `rune new` starts a project in a new directory, and `rune init` in one that is there. It has no
  mods yet.
- `rune new --template OWNER/REPO` starts from a copy of a project on GitHub, or in any Git
  repository by its URL. `OWNER/REPO/DIR`, or `--dir`, picks one of several projects in a
  repository, and `--tag` a tag or branch. It needs Git.
- `rune completions` prints what completes the command: a script for Bash, Elvish, fish, PowerShell or
  Zsh, or a spec for carapace, inshellisense or usage.
- `rune check` finds all that is wrong with a project, as `rune run` does, without starting it.
- `--format json` and `--format toon` for `rune check`, `rune toolchain list`, `rune rpak list`, `rune rpak inspect`,
  `rune config show`, `rune scribe search` and `rune scribe store list`, with a `code` for what fails. What they print may
  still change.
- `rune scribe new` and `rune scribe init` start a mod written in Rust, and `rune scribe build`
  builds it. Building takes Rust, with its `wasm32-wasip2` target, and the same version in
  `Cargo.toml` as in `rmod.toml`.
- `rune run` and `rune pack` build the mods given by `path` that are written in Rust, so that they
  are never outdated. `--no-build` uses their components as they are.
- `rmod.toml` can take the version of a mod from its `Cargo.toml` or `package.json`, with
  `version = { from = "Cargo.toml" }`. Earlier versions of `rune` cannot read such a mod from its
  directory. Published and packed, it has the version itself.
- Mods can have a scope in their name, as in `@alice/physics`. `rune.toml` calls them by an alias:
  `physics = "@alice/physics@1.2"`. `[dependencies]` in `rmod.toml` is written the same way. Earlier
  versions of `rune` cannot read either.
- `rmod.toml` can name a JSON Schema of the mod's config, with `[config]`. `rune scribe publish`
  checks it. A project writes the config in `config/<alias>.toml`, which `rune run` and `rune pack`
  check by the schema, and rpaks hold. The mod gets it as JSON. With `"x-rmod-asset": "image"` in the
  schema, a string is the path of an image in `assets`, which has to be there. Earlier versions of `rune` cannot read
  such mods, and earlier runtimes cannot run them.
- `rune scribe scope create`, `list`, `add` and `remove`, for the scopes that mods in a registry are
  named in, and who publishes the mods in them. Changing scopes needs another token than publishing
  does, which starts with `account_`. The first change gets it from the browser.
- `rune scribe login` gets a token from the browser, where you sign in and allow it. `--paste` reads one
  that was made on the account page.
- A mod given by `path` can have another name in its `rmod.toml` than in `rune.toml`.
- `rune pack` packs a project with its mods and assets into one file, an rpak, and
  `rune run game.rpak` runs it. The format is a draft: a later `rune` may not run an rpak made
  now.
- `rune rpak inspect game.rpak` shows what is in an rpak, and the runtimes it is for, without running it.
- `rune rpak list`, `remove` and `clean`, for the rpaks that `rune run` unpacked.
- `.rpakignore`, written as a `.gitignore`, leaves assets out of an rpak. Hidden files are left out
  without it. Assets whose paths not every system can have, such as two that differ only in case, are
  refused.
- `rune run --web`, to run a project in a browser. Experimental: it needs a local build of the web
  runtime, which no release has yet.
- `rune run` and `rune pack` take games that other engines, such as Godot and GDevelop, exported for the web:
  projects with the export in `assets` and `html = "1"` in `[compat]`. They run in the browser. An rpak that is
  not the one of its name that was run before only gets the saves of that one if the user says so.
  Experimental: what `html = "1"` means may change.
- `rune self uninstall --dry-run` says what would be removed, without asking or removing anything.

- Mods that other mods depend on need not be in `rune.toml`: `rune run`, `rune pack` and
  `rune scribe install` pick versions of all that fit together, and say which requirements do not agree if there
  are none. In an rpak they are in `deps/`. Earlier versions of `rune` cannot read such an rpak, nor run such a
  project.
- Mods can configure the mods they depend on, with `config` and `bind` in `[dependencies.<alias>]` of
  `rmod.toml`. Two that write the same item cannot be in one project. Earlier versions of `rune` cannot read such
  an `rmod.toml`.
- `rune config new MOD` writes a config to start from, with every value the mod takes as a comment. Text
  editors complete and check configs by a copy of the schema in `.rune`, which `rune run` and `rune pack` make.
- `rune scribe build`, `rune run` and `rune pack` write the config schema of a mod that has an example
  `examples/config_schema.rs` which prints it, such as from a Rust struct.
- `rmod.toml` has a JSON Schema, by which text editors complete and check it. `rune scribe new` and `rune scribe init`
  name it in the first line.
- `rune config show` prints what each mod gets as its config, and where every value is from.
- With `"x-rmod-project-only": true` at an item in the schema of its config, a mod leaves that to the project: other
  mods can pass it on, but not decide it. `rune scribe publish`, `rune scribe install`, `rune run` and `rune pack`
  check that. Earlier versions of `rune` ignore it.
- `rmod.toml` can name components that others can give entities, with `[components.<name>]` and a JSON Schema of their
  values. `rune scribe publish` checks them. Earlier versions of `rune` cannot read such mods.
- Components in `rmod.toml` can have `signals`, which they give, and `actions`, which they take. Earlier versions
  of `rune` cannot read such mods.
- A project can place entities in `scenes/main.toml`, with components of its mods and Rune's own `rune.transform`,
  `rune.sprite` and `rune.camera`. `rune run` and `rune pack` check them by their schemas, and rpaks hold them.
  Earlier runtimes cannot run such a project. Earlier versions of `rune` ignore its scenes, and cannot read its rpak.
- A scene can join a signal to actions of entities, without code: with `on.mods.ui.button.pressed = [{ to = "gate",
  do = "mods.castle.door.open" }]`, a button of one mod opens a door of another.
- `[actions.<name>]` in `rmod.toml` is what a mod itself can be told to do. Scenes join signals to it with
  `do = "mods.score.add"`. Earlier versions of `rune` cannot read such mods.
- A scene can have others in it, with `scene = "camp"`. `rune run` and `rune pack` refuse one that is in
  itself or not there.
- A mod can say what it requires of the runtime, with `requires = ["render2d"]` in `[runtime.rune]` of `rmod.toml`.
  `rune run` does not start a project if the runtime, or `--minimal`, lacks any of it, and says which mods require
  what. `rune scribe publish` refuses names that Rune does not know, and other keys in the table, and warns
  of what the mod looks like it requires but does not say. `rune rpak inspect` shows what an rpak needs in all.
- Text editors complete and check scenes by `.rune/scene.schema.json`, which `rune run` and `rune pack` write.
- `rune scribe build`, `rune run` and `rune pack` write the schemas of a mod's components that an example
  `examples/component_schemas.rs` prints, as they do that of its config.

### Changed

- `rune run` prints `Running: ...` on stderr, so that stdout only has what the project prints.
- `rune run` and `rune pack` say at once all mods that cannot be built, and else all that does not fit in mods, configs and
  scenes, and not only the first kind.
- `entry` in `rmod.toml` cannot have `\`, `:`, or parts that are `.` or empty, so that it is the same path
  on every system.
- `rune.toml` has the Rune versions a project works with in `[compat]`, as `rmod.toml` does, and not
  in `[project]`. Write

  ```toml
  [compat]
  rune = "0.0.2"
  ```

  in place of `rune = "0.0.2"` in `[project]`, which is now ignored as any unknown field: the
  project would run with any version. Earlier versions of `rune` ignore `[compat]` in the same way.
- `[compat]` can name other runtimes, any one of which is enough. Every value has to be a version
  requirement. What names others but not `rune` is not run. `[runtime.<name>]` is for settings that
  one runtime reads. Earlier versions of `rune` cannot read an `rmod.toml` with either.
- `name` in `[project]` has to be written as that of a mod: `my_game`, or `@alice/my_game`. What
  people see goes in `title`, which is new.
- Registries only have mods in scopes. One with a bare name, as in `physics = "1.2"`, is only looked
  for in the mod store.

### Removed

- `rune scribe owner`: the members of a scope publish its mods.
- Archives for macOS, for now: build `rune` from source there.

## 0.1.3 - 2026-12-28

### Added

- `rune scribe publish`, `yank`, `owner` and `search`, to publish mods to a registry, manage
  them and find them.
- `rune self uninstall` removes a `rune` that Rune's installer installed, and what the installer
  added to `PATH`. It asks whether to delete runtimes, mods and registry tokens too. For one
  installed another way, it says how to uninstall it instead.

## 0.1.2 - 2026-12-27

### Added

- Archives and installers for Windows, macOS and Linux on GitHub Releases, so that installing
  `rune` no longer takes Rust. They install it in `~/.rune/bin`, or `$RUNE_HOME/bin`.

## 0.1.1 - 2026-12-26

### Changed

- Runtimes are downloaded through `dist.runeengine.org`, which redirects to GitHub Releases, so
  that they can move without a new version of the command.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
