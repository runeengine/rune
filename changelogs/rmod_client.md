# Changelog of `runeengine_rmod_client`

`rmod_client`: the client for the rmod registry API. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `Client::scope`, `Client::create_scope`, `Client::add_members` and `Client::remove_members`.
- `Client::info`, and `Client::accounts_url`, which says where the scopes of a registry are changed: at
  the registry itself, or at an accounts server.
- `Client::token_request_url` and `Client::exchange_token`, to get a token that a person allows in the browser.
- `Error::InvalidScope`.

### Changed

- Breaking: names of mods without a scope are refused with `Error::InvalidName`, before a request is
  made: registries have none.
- Breaking: the new variant of `Error` has to be handled where it is matched exhaustively.

### Removed

- Breaking: `Client::owners`, `Client::add_owners` and `Client::remove_owners`. The members of a
  scope publish its mods.

## 0.1.1 - 2026-12-28

### Added

- `Client::search`, `Client::owners`, `Client::add_owners` and `Client::remove_owners`.

## 0.1.0 - 2026-12-25

### Added

- First version on crates.io, 0.1.0.
