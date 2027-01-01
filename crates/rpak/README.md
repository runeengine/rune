# rpak (`runeengine_rpak`)

The rpak package format, as
[specified in `docs/spec/rpak.md`](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md).

An rpak is a packaged project of a runtime, such as Rune: its mods and assets bundled so it can be published to the
rpak registry, downloaded and run by the rpak launcher. An rpak can be a game or an
application.

This crate owns the format itself (package manifest, building and unpacking archives,
validation). It is used by every component that touches packages — the rune CLI that builds
them, [`rpak_registry`](https://github.com/runeengine/rune/tree/main/crates/rpak_registry) that stores them and
[`rpak_launcher`](https://github.com/runeengine/rune/tree/main/crates/rpak_launcher) that runs them — so it must stay free of server, network
and UI dependencies.

## What it does

- **`Package::from_archive`** reads an [archive](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#archives), and checks that its mods are those the
  manifest and lockfile mean and that nothing else is in it. It caps how much one may expand to
  (`Limits`).
- **`Package::from_project_dir`** packs a project directory and its mods, resolved by the caller. It also
  returns the assets that [`.rpakignore`](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#assets) and the defaults leave out.
- **`Package::unpack`** makes a project directory of it. What the manifest and lockfile are called there is
  given to both (`ProjectFiles`).
- **`read_configs`** finds the [configs](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#configs) a project gives its mods. Whether they fit the
  schemas is not checked here, but by `rune pack` and `rune run`.
- **`read_scenes`** finds the [scenes](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#scenes), and `Scene` reads one. The same
  holds for the schemas.
- Archives are built deterministically, as
  [rmod](https://github.com/runeengine/rune/tree/main/crates/rmod)'s are.

## Status

- Implemented, as a draft that will change: building, reading and checking archives in memory.
- `rune pack` makes one of a project.
- `rune run <file>.rpak` runs one: it unpacks it with `Package::unpack` and runs the directory. A
  prototype runs them in a browser, see
  [`docs/design/web.md`](https://github.com/runeengine/rune/blob/main/docs/design/web.md).
