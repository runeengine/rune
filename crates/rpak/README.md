# rpak (`runeengine_rpak`)

The rpak package format.

An rpak is a packaged project of a runtime, such as Rune: its mods and assets bundled so it can be published to the
rpak registry, downloaded and run by the rpak app. An rpak can be a game or an
application.

This crate owns the format itself (package manifest, building and unpacking archives,
validation). It is used by every component that touches packages — the rune CLI that builds
them, [`rpak_registry`](https://github.com/runeengine/rune/tree/main/crates/rpak_registry) that stores them and
[`rpak_app`](https://github.com/runeengine/rune/tree/main/crates/rpak_app) that runs them — so it must stay free of server, network
and UI dependencies.

## Archives

An rpak archive (`<name>-<version>.rpak`) is a gzip-compressed tar of regular files:

```text
rpak.toml                      the project's manifest, as its author wrote it
rpak.lock                      its lockfile, if it has one
mods/<alias>/rmod.toml         every mod the manifest declares, wherever it came from
mods/<alias>/<entry>
mods/<alias>/<schema>          that of its config, if the mod takes one
config/<alias>.toml            what the project configures a mod with, as its author wrote it
assets/...                     the project's assets
```

- The manifest and lockfile are named the same whatever runtime an rpak is for. What they are
  called in a project directory is given to packing and unpacking (`ProjectFiles`): `rune.toml` and
  `rune.lock` for Rune (see
  [`docs/design/rpak-format.md`](https://github.com/runeengine/rune/blob/main/docs/design/rpak-format.md)).
- Every mod is bundled, so running an rpak needs no registry and no mod store. A mod is
  always at `mods/<alias>`, by what the manifest calls it and not by its own name: its `path` in
  the manifest, if it has one, is where it was on the author's machine and is not used.
- Reading an archive checks that the bundled mods are exactly those declared, that they match
  the version requirements, each other's dependencies and the content hashes in the lockfile,
  and accepts no other file.
- Configs are only taken for mods that have a schema. Whether they fit it is not checked here, but by
  `rune pack` and `rune run`.
- It caps how much an archive may expand to (`Limits`), since archives come from anyone.
- Archives are built deterministically, as [rmod](https://github.com/runeengine/rune/tree/main/crates/rmod)'s are.

`Package::from_project_dir` packs a project directory and its mods, resolved by the caller.

### `.rpakignore`

Everything in `assets` is packed, but for what `.rpakignore`, next to the manifest, leaves out. It
is written as a `.gitignore`, with paths from the project directory:

```gitignore
# What assets are made from
*.psd
/assets/raw/
# Hidden files are left out unless they are taken back
!/assets/.keep
```

- Hidden files (`.*`), `Thumbs.db` and `desktop.ini` are left out without it.
- `.gitignore` is not read: assets that are built, and so not in Git, belong in the rpak.
- It only applies to `assets`: nothing else of a project is packed but the manifest, the lockfile,
  mods and their configs. It is not packed itself.
- `rune run <project dir>` reads the directory as it is, so a file that is left out by mistake is
  only missed by the rpak: run that before sharing it.

## Status

- Implemented, as a draft that will change: building, reading and checking archives in memory.
- `rune pack` makes one of a project.
- `rune run <file>.rpak` runs one: it unpacks it with `Package::unpack` and runs the directory. A
  prototype runs them in a browser, see
  [`docs/design/web.md`](https://github.com/runeengine/rune/blob/main/docs/design/web.md).
