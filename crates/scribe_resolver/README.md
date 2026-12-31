# scribe_resolver (`runeengine_scribe_resolver`)

Dependency resolver for [scribe](https://github.com/runeengine/rune/tree/main/crates/scribe).

Given what a project requires, and the versions of mods there are, it picks one version of each mod
that is needed, so that every requirement is met, those of the mods on each other included. If there is no
such set of versions, it says which requirements do not agree.

It is pure logic with no I/O: a `Source` answers which versions there are and what they depend on, and is
only asked for what matters. So it can be tested in isolation and reused by other tools.

## Status

Implemented, and used by scribe. The search is backtracking with conflict sets, and is cut off after
100,000 versions tried.
