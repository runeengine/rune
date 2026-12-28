# Changelog of the front

The `rune` command, `runeengine_cli`. Kept by the rules of
[Changelogs](../docs/design/toolchains.md#changelogs).

## Unreleased

### Added

- `rune run game.rpak` runs an rpak, with the mods it bundles. No command makes one yet, and the
  format is a draft.
- `rune run --web`, to run a project in a browser. Experimental: it needs a local build of the web
  runtime, which no release has yet.

### Removed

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
