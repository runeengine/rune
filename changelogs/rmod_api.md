# Changelog of `runeengine_rmod_api`

`rmod_api`: the types of the rmod registry HTTP API. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- Scopes, which mods in a registry are named in: `ScopeDetails`, `Member`, `Role`, `NewMembers`,
  `Members`, `paths::scope` and `paths::scope_members`. Changing one needs a token that starts with
  `account_`, which registries refuse for anything else.
- `GET /api/v1/info`, answered with `RegistryInfo`, and `paths::info`. It names the accounts server that
  a registry leaves its accounts and scopes to, if any, where scopes are changed instead.
- Getting a token from the browser: the page `paths::token_request`, opened with a `TokenRequest`, and
  `POST /api/v1/tokens`, `paths::tokens`, which answers a `TokenExchange` with a `NewToken`.

### Changed

- Breaking: `IndexVersion::compat`, with every runtime a mod works with, replaces
  `IndexVersion::rune`. In JSON, it is `compat.rune` instead of `rune`.
- Breaking: the paths of a mod have two segments for its name, `@alice/physics`. In the route
  patterns, they are `{scope}`, with its `@`, and `{name}`.

### Removed

- Breaking: owners of mods. `Owners`, `OwnersChange`, `ModDetails::owners`, `paths::owners` and
  `paths::OWNERS_ROUTE` are gone: the members of a scope publish its mods.

## 0.1.1 - 2026-12-28

### Changed

- Documentation: a search looks in names only, and a mod whose versions are all yanked is
  found at its newest. No type changed.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
