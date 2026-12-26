# rpak_registry (`runeengine_rpak_registry`)

Web server for the rpak registry, where [rpak](https://github.com/runeengine/rune/tree/main/crates/rpak) packages are published, searched and
downloaded.

Package-agnostic parts (authentication, uploads, storage, versioning) are meant to live in
[`registry_core`](https://github.com/runeengine/rune/tree/main/crates/registry_core), shared with [`rmod_registry`](https://github.com/runeengine/rune/tree/main/crates/rmod_registry); this crate
adds what is specific to rpaks.

## Status

Not implemented yet.
