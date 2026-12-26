# scribe_cli (`runeengine_scribe_cli`)

Standalone command-line entry point for [scribe](https://github.com/runeengine/rune/tree/main/crates/scribe), installed as the `scribe` binary.

The commands themselves are defined in the `scribe` crate (`scribe::cli`), so `scribe <command>`
and `rune scribe <command>` always accept the same arguments. This crate only parses them and
hands them to `scribe::cli::run`; keep logic out of it.
