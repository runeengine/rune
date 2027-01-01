# rune_toolchain (`runeengine_toolchain`)

Versions of the Rune runtime installed side by side, and picking the one a project needs. The
package is named `runeengine_toolchain` (`rune-toolchain` is taken on crates.io); the library
is `rune_toolchain`.

The `rune` command is a front that updates itself, while each project, and each rpak, needs
the runtime of the Rune version it was made for. Runtimes are kept apart, one directory per
version, and started as separate processes. The design is in
[`docs/design/toolchains.md`](https://github.com/runeengine/rune/blob/main/docs/design/toolchains.md).

## Layout

```text
<toolchains>/            such as ~/.rune/toolchains
└── <version>/           named exactly after the version, such as 0.3.2
    ├── toolchain.toml
    └── ...              the runtime's executable and its files
```

```toml
# toolchain.toml
version = "0.3.2"
contracts = [1]                 # versions of the front to runtime contract it speaks
executable = "rune-rt"          # relative to the toolchain directory
features = ["render", "window"] # what mods can require of it
```

- A directory whose name is not exactly a version, or without `toolchain.toml`, is not a
  toolchain and is ignored, so a toolchain can be unpacked under a temporary name and
  renamed into place.
- `toolchain.toml` may hold fields this crate does not know: a runtime may be newer than the
  front reading it.
- A toolchain is only used if it speaks a contract version this front supports
  (`SUPPORTED_CONTRACTS`).

## Known projects and gc

```toml
# <toolchains>/projects.toml
[[project]]
dir = "/home/me/games/hello"
rune = "^0.3"                   # its requirement when last run, if it had one
```

- `Toolchains::remember_project` records a project run; `known_projects` and
  `forget_projects` read and trim the list.
- `Toolchains::unused(requirements, yanked)` lists the installed toolchains that none of the
  requirements would pick, nor a project without one: what `rune toolchain gc` removes.

## Linked toolchains

A local build of the runtime can be used without installing it, under a name:

```text
<toolchains>/links/<name>.toml   path = "/path/to/rune/target/debug"
```

```rust
toolchains.link("dev", "target/debug")?;   // rune toolchain link dev target/debug
```

- The directory must hold a `rune-rt` executable. It is not copied: the link follows it
  as it is rebuilt.
- Its version and contracts are not recorded: the front asks the runtime each time it uses
  the link (`rune-rt --toolchain-metadata`, which prints its `toolchain.toml`).
- Link names start with a lowercase letter and never read as a version requirement, so
  `rune +<toolchain>` always means one or the other (`Override`).
- A linked toolchain is only picked by name (`rune +dev run`), never because its version
  matches: a local build is not the release of the same version.

## Picking a toolchain

```rust
use rune_toolchain::{Request, Toolchains};

let toolchains = Toolchains::new(rune_home.join("toolchains"));
let request = Request {
    override_toolchain: None,            // `rune +0.4 run` or `rune +dev run`
    requirement: Some("0.3".parse()?),   // from rune.toml
};
match toolchains.select(&request)? {
    Some(selection) => { /* start it, see below */ }
    None => { /* install a matching version first */ }
}
```

1. With an override, the newest installed toolchain that matches it.
2. Otherwise the newest installed toolchain that matches the requirement (`Reason::Newest`)
   and that `Request::yanked` (the releases the index marks yanked) does not list, or else
   the newest yanked one that matches (`Reason::Yanked`).

No version is locked: a project, or an rpak, runs with any installed release its requirement
allows (see [Choosing a version](https://github.com/runeengine/rune/blob/main/docs/design/toolchains.md#choosing-a-version)).

## Starting a runtime

`Launch` is the front to runtime contract, used by both sides: the front builds the command
with `Toolchain::command`, and the runtime ([`rune_runtime`](https://github.com/runeengine/rune/tree/main/crates/rune_runtime)) reads it with
`Launch::parse`.

```text
rune-rt --contract 1 [--minimal] [--debug] [--mods <file>] -- <absolute project dir> [<project arg>...]
```

- The contract version comes first; the front uses the newest one both sides speak.
- The front resolves the project's mods and lists them in a file named by `--mods`
  (`ModList`: each mod's id, version, absolute directory and entry, in TOML); without it the
  project has none. The runtime never reads `rune.toml`'s mods, `rune.lock` or the mod store.
- Until the runtime is 1.0.0, version 1 may still change incompatibly (see "Before 1.0" in the design).
- Arguments after the project directory are the project's own (`rune run -- ...`), never
  read as the runtime's options.
- Exit codes: 0 when the project ends normally, `EXIT_FAILURE` (1) when it cannot be run or
  fails, `EXIT_USAGE` (2) when the runtime does not understand how it was started.

```rust
let launch = Launch { project_dir, minimal: false, debug: false, args: Vec::new(), mods: None };
let status = selection.toolchain.command(&launch).unwrap().status()?;
```

## Installing

With the `install` feature (the front enables it; a runtime does not), toolchains are
installed from a distribution server, as
[`docs/design/toolchains.md`](https://github.com/runeengine/rune/blob/main/docs/design/toolchains.md) describes:

```rust
use rune_toolchain::{Dist, TARGET, Toolchains};

let dist = Dist::from_env()?;              // RUNE_DIST_SERVER, RUNE_DIST_TRUSTED_KEYS
let index = dist.index()?;                 // downloaded and its signature checked
if let Some((version, archive)) = index.select(&"0.3".parse()?, TARGET) {
    toolchains.install(&dist, version, archive)?;
}
```

- The index (`index.json`) must be signed (minisign) by a trusted key: `OFFICIAL_KEYS` (the
  primary key, which signs in CI, and an offline backup) and keys from
  `RUNE_DIST_TRUSTED_KEYS`.
- `Index::select` picks the newest version matching a requirement that is not yanked, has an
  archive for `TARGET` (this front's target triple) and speaks a supported contract. A
  yanked version is only picked when pinned exactly (`=0.3.2`).
- `Toolchains::install` downloads the archive, checks its size and SHA-256 against the
  index, unpacks it under a temporary name (only regular files and directories at relative
  paths), checks its `toolchain.toml` against the index and renames it into place. An
  installed version is not downloaded again.
- Servers: `Server::Official` (`dist.runeengine.org`, which redirects to GitHub Pages for
  the index and GitHub Releases for archives), or a mirror from `RUNE_DIST_SERVER`, over HTTP(S)
  or from a `file://` directory.
- `Dist::index_cached(&toolchains, max_age)` keeps the last index downloaded, with its
  signature and when and where it came from, in `<toolchains>/index/`, and downloads it again
  only once it is older than `max_age`, or when the cached one came from another server or
  no longer verifies. When downloading fails it returns the cached one, whatever its age
  (`IndexSource::Stale`). `Dist::cached_index` reads the cached one without downloading.
  `Dist::with_timeout` bounds each request, for looking up the index before running a
  project.
- `Toolchains::install_signed(&keys, archive, file, signature, signature_name)` installs an
  archive without an index, checked by its own signature (`<archive>.minisig`, made by
  `cargo xtask publish-index`): signed by a trusted key, for `TARGET`, with a
  `toolchain.toml` describing the version its signature names (`SignedArchive`, from the
  trusted comment `rune-runtime <version> <target>`).

The `index` feature, which `install` includes, has the index alone, without network:
`Index` (its format, checks and `select`), `Archive::of` and `Archive::check` (size and
SHA-256), and `TrustedKeys`, which checks an index's signature (`TrustedKeys::verify`) and an
archive's (`TrustedKeys::verify_archive`).
Tools that write or check an index, such as `cargo xtask`, use the same code as fronts.

## Status

- Implemented: reading `toolchain.toml`, listing and removing installed toolchains, linking
  local builds, installing from a distribution server or from a signed archive, picking one
  for a request, contract version 1 with the project's arguments.
- Packaging runtimes and writing the index is `cargo xtask` ([`crates/xtask`](https://github.com/runeengine/rune/tree/main/crates/xtask)).
- `rune run` without `+TOOLCHAIN` picks the newest installed toolchain that matches the
  `compat.rune` in `rune.toml`.
- `rune run` looks for newer matching releases in the cached index and installs them, or one
  when none is installed (`crates/rune_cli/src/pick.rs`).
- `rune toolchain gc` removes what no project run so far would pick.
- The Rune home directory (`RuneHome`, with `toolchains_dir()`) lives in scribe; this crate
  takes the toolchains directory as an argument until it moves somewhere both can use.
