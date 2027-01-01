# scribe (`runeengine_scribe`)

Package manager for Rune mods.

scribe reads the mods a project declares in `rune.toml`, resolves them against the
[rmod](https://github.com/runeengine/rune/tree/main/crates/rmod) registry and installs them into a store shared by all projects. It is the
front end of the mod tooling: it ties together the manifest, the resolver and the registry
client.

## Mod store

Mods from the registry are installed once, into a store shared by every project, instead of
into each project (like Cargo's registry cache rather than `node_modules`):

```text
~/.rune/                          # or $RUNE_HOME
├── mods/<name>/<version>/<id>/   # rmod.toml, the files it names and .rune-store.toml;
│                                 # never modified in place
├── toolchains/                   # Rune runtimes, managed by `rune toolchain`
├── html/                         # which saves rpaks of web exports have, by `rune run`
└── credentials.toml              # API tokens saved by `scribe login`, by URL
```

`<name>` is two directories for a mod in a scope, as in `mods/@alice/physics/`.

`<id>` is the start of the mod's content hash (see [`rmod`](https://github.com/runeengine/rune/tree/main/crates/rmod)), and
`.rune-store.toml` records the full hash and where the mod came from (`registry+<url>`, or
`local` for `store add`). The same name and version with different files, from two registries
or from a registry and a local build, are different mods and are kept apart; the same files
are the same mod wherever they came from, and are stored once. Mods stored before content
hashes are ignored and downloaded again.

A project keeps `rune.toml` and `rune.lock`. Resolving them gives the absolute directory of
every mod: `path` dependencies from the project itself, other mods from the store (exactly
the mod `rune.lock` pins, or else the newest stored version that matches). Resolution never
touches the network, so the runtime can use it.

## Installing and `rune.lock`

`install` makes sure the store holds every mod `rune.toml` declares by version, and
[all that mods depend on](#what-mods-depend-on), then writes
`rune.lock` (see [`rpak_manifest`](https://github.com/runeengine/rune/tree/main/crates/rpak_manifest)), which pins each one by version, source
and content hash.

Only versions that work with the project are picked: those whose `compat.rune` contains
every Rune version the project's own allows (a project without one allows every
version, so only mods without `compat.rune` fit it). Mods without `compat.rune` always fit.

For each mod:

1. If `rune.lock` pins a version that still matches `rune.toml` and works with the project,
   exactly that mod is used. One that no longer works, after the project's `rune` changed,
   is picked again as below.
   If it is not stored, it is downloaded from the registry the lockfile names, and must
   have the locked content hash (its archive may differ, such as after the registry
   rebuilt it). Locked versions are kept even after a newer one is published
   or the locked one is yanked.
2. Otherwise the newest matching version in the store that works with the project is used. With a registry, only copies
   from that registry or local builds count.
3. Failing that, the newest matching version that is not yanked and works with the project
   (by the `rune` the registry's index lists for it) is taken from the registry
   given by `--registry` or `RUNE_REGISTRY`. If the store already holds the same files (same
   content hash, from elsewhere), that copy is used; otherwise the archive is downloaded,
   checked against the checksum the index lists before it is unpacked, and its files
   against the content hash. Mods with a bare name stop at the store: those in registries are
   in a scope.

When no matching version works with the project, `install` says which versions match and
which Rune versions each works with. `path` mods are not picked, so `install` checks them
afterwards, with every other mod: it fails, naming the mods that do not fit
(`incompatible_mods`), after writing `rune.lock`. Resolving without `rune.lock` (as the
runtime does) prefers a stored version that works with the project too, and falls back to
the newest matching one.

### What mods depend on

Mods that others depend on need not be in `rune.toml`. A project has one version of each mod, which has
to match what the project and all its mods require. scribe searches for versions that fit together: the
order above says which it tries first, and it tries others where a requirement is not met. So a locked
version changes only if it has to. If none fit together, it says which requirements do not agree, and of
which mods. Those that nothing needs any more are left out of `rune.lock`.

A mod given by `path` is the one that others depend on by its name, whatever its version.
A mod whose archive has other dependencies than the registry's index says is refused.

The command `scribe install` then checks that the mods can be used together, whatever the project configures. It
fails if two [write the same item](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#what-mods-write-in-configs) of
a config, or one writes what
[only the project decides](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#items-that-only-the-project-decides).
`rune.lock` is written before that.

Commit `rune.lock` with the project, so that every machine gets the same mods. To move to a
newer version, change the requirement in `rune.toml` (or remove the mod from `rune.lock`).

## Commands

```sh
scribe new PATH [--name NAME]     # start a mod, written in Rust, in a new directory
scribe init [PATH] [--name NAME]  # the same in a directory that is there, keeping its files
scribe build [DIR]                # build a mod written in Rust into its entry
scribe install [--project DIR] [--registry URL]
                                  # install missing mods and write rune.lock
scribe login [--paste] --registry URL
                                  # get an API token from the browser, and save it
scribe logout --registry URL      # forget it, and the one to manage scopes
scribe search [QUERY] [--page N] [--registry URL]
                                  # list the mods whose name contains QUERY
scribe publish [DIR] [--registry URL]
                                  # publish a built mod directory
scribe yank NAME VERSION [--undo] [--registry URL]
                                  # keep a version from being picked by new projects
scribe scope create @SCOPE [--registry URL]
                                  # create the scope that your mods are named in
scribe scope list @SCOPE [--registry URL]
scribe scope add @SCOPE LOGIN... [--admin] [--registry URL]
scribe scope remove @SCOPE LOGIN... [--registry URL]
                                  # manage who may publish and yank its mods
scribe store path                 # print the store location
scribe store list                 # list stored mods
scribe store add DIR [--force]    # copy a built mod directory into the store
scribe store remove NAME VERSION  # remove every stored copy of a version
```

The same commands are available as `rune scribe ...`. `RUNE_REGISTRY` stands in for
`--registry` in all of them.

`new` and `init` write the files in [`template`](https://github.com/runeengine/rune/tree/main/crates/scribe/template): a crate that uses
[`rune_mod`](https://github.com/runeengine/rune/tree/main/crates/rune_mod), and its `rmod.toml`. A test keeps its
`compat.rune` and its `rune_mod` like those of `minimal_mod` in
[`examples`](https://github.com/runeengine/rune/tree/main/examples): change both together.

`build` runs `cargo build --release` for `wasm32-wasip2`, which has to be installed
(`rustup target add wasm32-wasip2`), and copies the component of the crate to the `mod.entry` of
`rmod.toml`, whatever the crate is named. It fails if the crate and `rmod.toml` have different
versions; a crate without a version is fine. If the crate has an example `examples/config_schema.rs`, `build` runs
it on this machine and writes what it prints to the config schema that `rmod.toml` names. An example
`examples/component_schemas.rs` prints those of the mod's components, in a JSON object by their names. `rune run` and `rune pack` build the mods a project
gives by `path` in the same way. Mods in other languages are built with their own tools.

`login` opens a page of the registry, where you sign in and allow the token, which the browser brings back
to `scribe` on `127.0.0.1`. It is for this machine, and expires after 90 days. Where no browser can do so, make a
token on the account page (`URL/account`) and give it to `login --paste`, which reads it from standard input.
So does `login` without a terminal, such as in CI.

`publish` and `yank` use the token saved by `login` for that registry. Changing scopes needs another
one, which starts with `account_`. The first change gets it from the browser too, at the registry or
at the accounts server that the registry names. `login --paste` also takes one made there.
`publish` does not build the mod: it sends `rmod.toml` and the files it names, as they are in
the directory, but for a version taken from `Cargo.toml` or `package.json`, which it writes out.
It first checks the
[schema](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#config-schemas) of the mod's config, if it takes one, and those of its
[components](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#schemas-of-components).
It refuses names and keys in `[runtime.rune]` that Rune does not know, and warns of what the mod looks like it
[requires](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#runtimes) without saying so.
It also checks what the mod
[writes in the configs](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#what-a-mod-writes-in-their-configs)
of the mods it depends on, by the schemas of the newest versions that will do. What cannot work is an error, and
what does not work with every value is a warning.
Published versions are for good: they can be yanked, but not replaced or deleted.

Mods in a registry are named in a scope, as `@alice/physics`. `scope create` makes one, with you as
its admin. Its members publish and yank its mods, and its admins also add and remove members. The
`@` can be left out in these commands: in PowerShell, `@alice` has to be quoted.

## Role

- Reads `rune.toml` through [`rune_manifest`](https://github.com/runeengine/rune/tree/main/crates/rune_manifest) and `rmod.toml` through
  [`rmod`](https://github.com/runeengine/rune/tree/main/crates/rmod).
- Picks mod versions with [`scribe_resolver`](https://github.com/runeengine/rune/tree/main/crates/scribe_resolver).
- Fetches mods from the rmod registry with [`rmod_client`](https://github.com/runeengine/rune/tree/main/crates/rmod_client).
- Defines the command line shared by the standalone `scribe` binary
  ([`scribe_cli`](https://github.com/runeengine/rune/tree/main/crates/scribe_cli)) and `rune scribe` (behind the `cli` feature).

## Status

- Implemented: the mod store, keeping mods apart by content hash, offline
  resolution, downloading missing mods from a registry (`install --registry`, or
  `RUNE_REGISTRY`), `rune.lock`, and every command above.
- Not yet: `update` (moving locked mods to newer versions), `--locked` (failing instead of
  changing `rune.lock`), `add`.
