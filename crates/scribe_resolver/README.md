# scribe_resolver (`runeengine_scribe_resolver`)

Dependency resolver for [scribe](https://github.com/runeengine/rune/tree/main/crates/scribe).

Given the mods declared in `rune.toml` and the versions available in the rmod registry, it
selects a set of versions that satisfies every requirement, including the mods' own
dependencies.

It is pure logic with no I/O: available versions are passed in, so it can be tested in
isolation and reused by other tools (for example if rpaks come to depend on mods).

## Status

Not implemented yet.
