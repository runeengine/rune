# Changelog of `runeengine_scribe`

`scribe`: the package manager that resolves mods. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `RuneHome::rpaks_dir`, where the front unpacks rpaks.
- `RuneHome::html_dir`, where the front remembers which saves it gave to web exports.
- `new_mod` and `init_mod`, which start a mod written in Rust, and `build_mod`, which builds one.
  They are the commands `new`, `init` and `build`, as variants of `cli::ScribeCommand`.
  `build_mod` fails if the crate and `rmod.toml` have different versions, and can be told not to
  download anything.
- `Error::AlreadyExists`, `Error::Build` and `Error::NoCargo`.
- Mods in scopes, such as `@alice/physics`: `install`, `resolve` and the mod store take them.
- `ResolvedMod::alias`, what the project calls the mod.
- The commands `scope create`, `scope list`, `scope add` and `scope remove`, as
  `cli::ScopeCommand`, and `Error::NoScope`. Changing a scope needs a token of its own, which starts
  with `account_`, at the server that keeps the accounts of the registry: `Error::NoAccountToken`.
- `Credentials::account_token`, `set_account_token`, `remove_account` and `has_account_tokens`. The
  command `login` saves these tokens too, apart from those for registries, and `logout` forgets both.
- The command `login` gets a token from the browser, where a person signs in and allows it, and nothing is
  copied. `login --paste` reads one from standard input, as `login` still does without a terminal. Changing a
  scope gets the token for it in the same way, the first time: `Error::NoTokenFromBrowser`.
- Mods that take a config: their schema is stored, and `publish` checks it.
  `ResolvedMod::config_schema` has its path.
- What mods depend on is picked, downloaded, locked and resolved without being in `rune.toml`, with versions
  that fit together.
- `Error::TooHard`, if finding them takes too long.
- `publish` checks what a mod writes in the configs of those it depends on, and `install` that no two mods
  write the same: `Error::Passed` and `Error::Configs`.
- `build_mod` runs the example `config_schema` of a crate, if it has one, and writes the config schema of the mod
  with what it prints. The example `component_schemas` does so for the schemas of components.
- `publish` and `install` check that mods leave to the project what only that decides.
- Mods can name components, with `[components.<name>]` in `rmod.toml`. `publish` checks their schemas.
- `ResolvedMod::runtime`, the settings of a mod for single runtimes.
- `publish` refuses a mod with names or keys in `[runtime.rune]` that Rune does not know: `Error::RuntimeTable`.
  It warns of what the mod looks like it requires but does not say.
- `output`, with the feature `cli`: what commands print with `--format json` and `--format toon`, and `Failure`, an error
  with a `code`. The commands `search` and `store list` have that option.
- `new_mod` and `init_mod` write an `rmod.toml` that names its JSON Schema, for text editors.
- `new_mod` and `init_mod` write an `rmod.toml` with an empty `requires`, and say what it is for.

### Changed

- Breaking: the new variants of `cli::ScribeCommand` and `Error` have to be handled where they
  are matched exhaustively, and so do the new fields of `ScribeCommand::Login`, `ScribeCommand::Search`
  and `StoreCommand::List`.
- Breaking: `ResolvedMod` has new fields, `alias` and `config_schema`. `ResolvedMod::name` is the mod's own name, which
  can have a scope: `alias` is what can name it in the runtime.
- Breaking: `ResolvedMod::compat`, `StoredMod::compat` and `Incompatible::compat`, with every runtime
  a mod works with, replace `ResolvedMod::rune_compat`, `StoredMod::rune_compat` and the requirement
  in `Incompatible`.
- The Rune versions a project works with are read from `[compat]`. Projects that are not for Rune are
  refused, and mods that are not are never picked.
- A mod given by `path` may be called something else in its `rmod.toml` than in `rune.toml`.
- `install` looks for mods with a bare name only in the store: those in registries are in a scope.
- Breaking: `install` takes the project directory, as it reads the `rmod.toml` of mods given by `path`.
- Breaking: `ResolvedMod::alias` is `None` for a mod that is not in `rune.toml`, but that another depends on.
- An archive whose dependencies are not those in the index of its registry is refused.

### Removed

- Breaking: `select` and `ModStore::find_for_rune`. Which version is picked depends on all mods of a project.
- Breaking: the commands `owner list`, `owner add` and `owner remove`, with `cli::OwnerCommand` and
  `Error::NotPublished`. The members of a scope publish its mods.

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
