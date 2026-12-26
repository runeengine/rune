# rpak (`runeengine_rpak`)

The rpak package format.

An rpak is a packaged Rune project: its mods and assets bundled so it can be published to the
rpak registry, downloaded and run by the rpak app. An rpak can be a game or an
application.

This crate owns the format itself (package manifest, building and unpacking archives,
validation). It is used by every component that touches packages — the rune CLI that builds
them, [`rpak_registry`](https://github.com/runeengine/rune/tree/main/crates/rpak_registry) that stores them and
[`rpak_app`](https://github.com/runeengine/rune/tree/main/crates/rpak_app) that runs them — so it must stay free of server, network
and UI dependencies.

## Status

Not implemented yet.
