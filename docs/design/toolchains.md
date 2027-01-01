# Rune toolchains

Status: draft design. Picking installed toolchains, linking local builds (`rune toolchain
link`, `rune +TOOLCHAIN run`), installing from a distribution server (`rune toolchain
install`) or from a signed archive (`--from`), the front to runtime contract, and packaging
runtimes and signing their index and archives (`cargo xtask`) are implemented
([`rune_toolchain`](../../crates/rune_toolchain), [`rune_runtime`](../../crates/rune_runtime),
[`xtask`](../../crates/xtask)), and the official keys are made. Runtimes are
released from 0.0.2 on, built and published by CI (see [Releasing](releasing.md)). `rune run` picks by `rune.toml`, looks for newer releases and
installs them as described here, `rune toolchain list` shows what a project would use,
`rune toolchain gc` removes what no project run so far would pick, `scribe install`
picks mods by their `compat.rune`, and `rune run` resolves mods in the front; the rpak launcher, the front's self-update and a settings file (the
settings are environment variables for now) do not exist yet.

How a machine keeps several versions of the Rune runtime and runs each project, or rpak, with
the version it needs: a version manager in the style of rustup or nvm, built into the `rune`
command.

## Problem

- Games pin their engine version, as with Unity or Godot: a project made for one Rune
  release must keep running on it, or on a compatible one, and published games are often
  never updated.
- The command line, on the other hand, should update itself, so that every author talks to
  registries with a current client (see [Compatibility](#compatibility-with-registries)).
- An rpak needs a given Rune version too: its mods import a host API, its assets have formats
  that change with Bevy, and its `rune.toml` and `rune.lock` have formats of their own. The
  rpak launcher has to run rpaks made for older versions.

One binary cannot be both auto-updated and chosen per project. So they are split.

## Front and runtimes

```text
rune                      front: auto-updated, no Bevy (`runeengine_cli`)
 ├─ scribe, publish, login, toolchain management
 └─ rune run  →  starts the runtime the project needs, as a separate process

~/.rune/                  (or $RUNE_HOME)
├─ toolchains/<version>/  one runtime per Rune version: a Bevy build of `runeengine`
├─ mods/...               the shared mod store, used by every version
└─ credentials.toml
```

- **Front**: `runeengine_cli`, which never links the runtime. It builds in seconds and holds
  everything that talks to registries, so only its version matters for registry
  compatibility. It updates itself.
- **Runtime**: a small binary around `runeengine`, one per version, never updated in place.
- Mods are wasm components, the same for every runtime, so the mod store stays shared.

## Choosing a version

`rune.toml` states the Rune versions a project works with:

```toml
[project]
name = "my_game"
version = "0.1.0"

[compat]
rune = "0.3.2"          # version requirement: 0.3.2 or a later 0.3.x
```

The requirement is read as Cargo reads one: `"0.3.2"` means `^0.3.2`, at least 0.3.2 and
below 0.4.0. It is both the oldest release the project works with and the range of releases
compatible with it (see [Compatibility between releases](#compatibility-between-releases)).

1. A command line override (`rune +0.4 run`) wins.
2. Otherwise, if a newer release that matches has been published since the newest installed
   one, it is installed and used (see [Newer releases](#newer-releases)).
3. Otherwise the newest installed version that matches the requirement is used.
4. Otherwise the newest released version that matches is installed, after asking (or without
   asking, when configured to), and used.

The version a project ran with is not recorded anywhere: not in `rune.lock`, and not in a
file of its own. `rune.toml` alone decides, so an rpak, which carries its `rune.toml`, runs
with whatever compatible release a machine has.

- **Why not lock it**: a lock would make every rpak ask for its exact release. A player
  would then download a runtime, tens of MB, for every patch release some rpak was made
  with, and keep running releases whose fixes have since been published. With a
  requirement, one runtime per compatible line (per minor version before 1.0, per major
  version after it) runs every rpak made for that line.
- **What it costs**: the author's machine and a player's may run different patch releases of
  the same line. That is what compatible releases promise to make harmless, and it is how
  fixes reach published games.
- **Pinning anyway**: an author who needs one exact release writes `rune = "=0.3.2"`. It is
  the exception: such a project needs that release installed, and never gets its fixes.
- **Raising the minimum**: a project that comes to rely on a fix raises its requirement
  (`rune = "0.3.3"`), so that machines with an older release of the line update.
- **Against the release, not the mod host API**: the requirement names Rune releases, not
  the version of the mod host API (the WIT package), and so does a mod's `compat.rune`.
  Releases are what is installed, listed in the index and named by authors; patch releases
  keep the API (see [Compatibility between releases](#compatibility-between-releases)), so
  the two could only differ across minor (or major) releases.

The front checks that the project's requirement fits the `compat.rune` of every mod it uses:
every version the requirement allows must be one each mod's `compat.rune` allows, since the
project may run with any of them (a project without a requirement allows every version, so
only mods without `compat.rune` fit it). `scribe install` (and `rune scribe install`) only
picks mod versions that fit, picks a locked version again once it no longer does, and fails
when a mod cannot fit (a `path` mod, or one with no fitting version), naming it; `rune pack`
checks the same, and publishing an rpak will.

### Newer releases

Choosing by requirement only pays off if fixes reach machines that already have a matching
release, without `rune toolchain install` by hand. So `rune run`, and the rpak launcher, look for
a newer matching release before starting a project:

- **When**: only when the toolchain is chosen by the requirement. An override
  (`rune +0.4 run`, `rune +dev run`) is used as given, and an exact pin (`=0.3.2`) has
  nothing newer to match.
- **How often**: the front keeps the last index it downloaded and checked, and when, under
  `toolchains/`. It downloads it again at most once a day; in between it uses the copy it
  has. The index is the only request: archives are only downloaded to install.
- **What counts as newer**: a release the index lists that matches the requirement, is newer
  than every installed one that does, is not yanked, has an archive for this target and
  speaks a contract this front does. It is installed as any toolchain is (see
  [Installing](#installing)), after asking, or without asking when configured to, as when
  nothing is installed; the rpak launcher asks in its own way. Declining runs the project with
  the installed release.
- **Without a terminal** (scripts, CI), nothing is installed unasked unless configured to:
  the front prints which release is available and how to install it, and runs the installed
  one.
- **Offline**: looking for a release never stops a project from running. When the index
  cannot be downloaded (no network, the server is down, it takes more than a few seconds),
  the front runs the installed release with the index it has, and tries again next time.
  Looking can be turned off, by a setting and for one run (`rune run --offline`).
- **Yanked releases**: an installed release that the index marks yanked is not picked by a
  requirement, unless it is the only matching one installed and no other can be installed;
  then it runs with a warning. An exact pin still picks it.
- **Older releases are kept**: installing 0.3.3 leaves 0.3.2 in place, for projects that pin
  it. `rune toolchain gc` removes releases that no requirement it knows of would pick.

## Compatibility between releases

Choosing by requirement only works if releases keep to semantic versioning, as published
games are never updated to follow them:

- A **patch** release (0.3.2 to 0.3.3) fixes bugs and nothing else that a project can tell.
  It keeps the mod host API (the WIT package and its version), the asset formats it loads,
  the formats of `rune.toml`, `rune.lock` and rpaks, the front to runtime contract
  versions it speaks, and the oldest systems it runs on (see [Supported
  platforms](#supported-platforms)). A project that runs on 0.3.2 runs on 0.3.3.
- A **minor** release before 1.0 (0.3 to 0.4), or a **major** release after it, may break
  any of these. Projects move to it by changing their requirement.
- A minor release after 1.0 only adds: everything made for 1.2 runs on 1.3.
- Before 0.1 there are no patch releases: any **0.0.x** may break any of these. Cargo's reading
  of requirements already has it so: `"0.0.1"` matches 0.0.1 alone. A project should not ask
  for `"0.0"`, which matches every 0.0.x.

A release that breaks this by mistake is yanked (see [Keeping versions](#keeping-versions))
and fixed in a new patch release.

### Until the runtime is 1.0.0

Backward compatibility is not supported, and breaking changes go on, in all code, documentation and
database schemas: the runtime, the front, scribe, the registries and their API, the formats of files,
and the contract between front and runtime. What counts is the version of the runtime, not that of
the crate or program changed. This goes before what the rest of this document asks for, such as
reading old formats or working with older registries, which holds from 1.0.0 of the runtime on.

- **Old forms are removed, not deprecated**: no code to read or migrate them.
- **Until the runtime is 0.1.0, nothing tells of old data**: the runtime, the front and the registries
  have no errors or warnings for data made before a breaking change. What happens with such data is not
  considered: it may fail with any error, or be read wrongly.
- **From 0.1.0 on, only the previous minor version is told of**: an error or warning may say what changed
  since the minor version of the runtime just before, such as in 0.3 for data of 0.2. Those for older
  versions are removed with each new minor version. The old data is still not read or migrated.
- **Mods are not kept working**: the interface they are built against can change or be replaced, and a
  mod made for an older runtime, published ones included, may have to be changed and built again. The
  runtime has no code to run such mods.
- **Databases are not migrated**: the schema is edited in place, and a database made with an older
  one has to be made anew.
- **Patch releases stay patches**: from 0.1 on, a breaking change goes in a new minor version, not
  in a patch release, as [above](#compatibility-between-releases). Nothing is kept for the sake of
  an older minor version.
- **Breaking changes are still marked**, in commits and changelogs, and in the versions of crates:
  Cargo picks those by their numbers, so a breaking change published as a compatible version would
  break the build of what is already released.

## Commands

```sh
rune toolchain list                  # installed versions, and which one this project would use
rune toolchain install 0.3           # newest 0.3.x
rune toolchain install --from rune-runtime-0.3.2-x86_64-pc-windows-msvc.tar.gz   # offline
rune toolchain remove 0.3.2
rune toolchain gc                    # remove versions no known project or rpak uses
rune toolchain link dev ./target/debug   # a local build, for engine development
rune +0.4 run                        # use another version once; also for `rune check`
rune run -- --level 2                # arguments for the project
rune run --offline                   # do not look for a newer release this time
rune check                           # find what is wrong with a project, without starting it
rune toolchain list --format json    # for programs; `toon` for coding agents (see agents.md)
rune completions powershell          # what a shell, carapace, inshellisense or usage completes it by
rune self uninstall                  # remove the front, if its installer installed it
```

## The rpak launcher

The rpak launcher uses the same `toolchains/` directory: before running an rpak it reads the
requirement in the rpak's `rune.toml` and starts the newest installed runtime that matches,
installing the newest matching release if none does. The rpak
registry lists each rpak's requirement, so that the launcher can show what will run before
downloading.

### Its screens are an rpak

The launcher is split in two: a thin native host, `rpak_launcher`, and its screens, which are to be an
rpak themselves (the UI rpak). None of this is implemented.

| Host (native) | UI rpak |
|---|---|
| Installs and picks runtimes, checks signatures | Store, search, an rpak's page |
| Resolves mods, downloads and starts rpaks | Library, settings, progress of downloads |
| Updates the UI rpak, and recovers when it is broken | Themes, and mods that extend the launcher |

- **Why an rpak**: the launcher needs lists, images, text input and waiting on the network, so it
  tests whether Rune can make applications and not only games. Its screens change without
  signing and notarizing a new executable, and mods can extend them.
- **Why not all of it**: an rpak needs a runtime to run, and installing one is the launcher's job.
  Installing runtimes and starting processes are also not things an rpak may do: a downloaded
  game could then start any program.
- **Host API**: the UI rpak asks the host for what it cannot do through a narrow API, such as
  `search`, `install` and `launch(id)`, never a path or a command to run. The host gives it
  only to the UI rpak it chose itself; no other rpak can ask for it in its `rune.toml`.
- **Confirmations are the host's**: mods that extend the UI rpak run with its API, so the host
  itself asks before installing, outside the UI rpak's window contents. This limits what a bad
  mod can do.
- **First start and recovery**: the host has minimal native screens of its own, for
  downloading the first runtime and for when the UI rpak does not start. A UI rpak ships with
  the launcher, and is what recovery goes back to. Starting offline also needs a runtime it runs
  with, already installed or shipped with the launcher.
- **Its runtime**: the UI rpak is run like any other, with the runtime its `rune.toml` asks
  for, which need not be the one a game uses. Before 0.1 it pins an exact version, as any
  0.0.x may break it. `gc` counts its requirement, and that of the UI rpak shipped with the
  launcher, as known.
- **With one runtime** ([iOS, consoles](#where-this-does-not-apply)): the UI rpak and the games
  run in the runtime the launcher embeds, which needs a way to switch between them.

Missing before the screens can be an rpak: UI for mods (`bevy_rune` turns on `bevy_ui`,
but no mod has been tried with it), a host API beyond the ECS, and a channel between the host and the runtime,
which the [contract](#front-to-runtime-contract) does not have.

So that the launcher does not wait for these, it is built in this order:

1. The rpak format, and running a local rpak.
2. Downloading, installing and starting rpaks, as a library without any UI.
3. A minimal native UI over that library, to start distributing the launcher.
4. The UI rpak, once mods can draw a UI and call the host. It replaces the native UI, except
   the screens for first start and recovery.

Still open: how the UI rpak's updates are signed and served, and what the channel between the
host and the runtime is.

## Front to runtime contract

The front and a runtime come from different releases: a new front starts old runtimes. What
passes between them is a contract of its own and must stay small, versioned and backward
compatible:

- How the runtime is started: executable path, arguments, environment.
- What it is given: the project directory, the mods the front resolved for it (see
  [Resolving mods](#resolving-mods)), and the project's own arguments (`rune run -- ...`).
- How it reports failure, such as a project it cannot run.

Each runtime ships a small metadata file next to its binary (its version and the contract
versions it speaks), so the front never has to start a runtime to learn what it is.

Version 1 is defined in `rune_toolchain::Launch` and spoken by `rune-rt`
([`rune_runtime`](../../crates/rune_runtime)), a thin executable around the `rune` library;
the library itself stays embeddable:

```text
rune-rt --contract 1 [--minimal] [--debug] [--mods <file>] -- <project dir> [<project arg>...]
```

The front resolves the project's mods and names the list with `--mods` (see [Resolving
mods](#resolving-mods)); without it, the project has no mods. Arguments after the project
directory are the project's, passed on as given; the runtime makes them the `ProjectArgs` resource
(`bevy_rune`). Mods cannot read them yet: wasvy gives mods no WASI arguments, and the host
API has no call for them.

### Running an rpak

`rune run game.rpak` runs it as a project directory, by the same contract, so runtimes know
nothing of rpaks:

- **Unpacked once**, to `~/.rune/cache/rpaks/<SHA-256 of the archive>`, under another name until
  all of it is there. Another build of the rpak gets a directory of its own.
- **A cache, not a library**: whatever is there can be unpacked again, so `rune rpak clean` removes
  all of it. While an rpak runs, the front holds a shared lock on its `rune.toml`, and it is not
  removed. Rpaks installed from a registry will be kept apart, since those are the user's to
  remove.
- **The directories are the only record**, as with mods and toolchains: no index or database
  that could disagree with them.
- **Its own mods**: those it bundles, checked against its `rune.toml` and `rune.lock` when it is
  read. Nothing is resolved, downloaded or written to its `rune.lock`.
- **Its toolchain** is picked, and remembered for `gc`, as for a project.

### In a browser

A prototype, in no release yet: `rune run --web` starts `web/rune-web-server` in the
toolchain directory in place of the runtime, by the same contract. It serves the project to a
browser, with a build of the runtime for it (see [Running an rpak in a browser](web.md)).

- **In the toolchain, not the front**: the browser's runtime is as much of one version as the
  native one, and so is the rpak format between the two. The front only learns the option.
- **Only linked toolchains have it**, once built. Releasing it means adding it to the archives, or
  as one of its own that is only downloaded for `--web`: it is the same on every platform but for
  the small server.

### Resolving mods

The front resolves mods and gives the runtime the result, as cargo does for rustc: the
runtime never reads `rune.lock`, `rune.toml`'s mod declarations, registries or the mod
store.

- **Why**: a runtime is used for years after its release, by the games made for it. If it read
  `rune.lock`, the lock's format could only change in ways the oldest runtime still in use
  reads. Resolved by the front, the lock, mod declarations and registries change with the
  front alone, and the contract is all that runtimes and fronts share.
- **One place for fetching**: downloading missing mods, offline use, and checking hashes
  and signatures happen in the front, next to installing toolchains. `rune run` downloads
  the mods missing from the store before resolving, as `scribe install` does (locked ones
  from the registry `rune.lock` names, new ones from `RUNE_REGISTRY`), without asking, as
  cargo fetches crates, and updates `rune.lock` (only warning when the project cannot be
  written to, such as an unpacked rpak). Nothing is fetched when the store has every mod;
  `--offline` (or `RUNE_OFFLINE`) fetches nothing. The rpak launcher is a front
  too and resolves the same way.
- **Building**: `rune run` and `rune pack` build the mods given by `path` that have a
  `Cargo.toml` before resolving, every time: only Cargo knows whether a component is outdated,
  and an outdated one would run, or be packed, without a word. `--no-build` skips it. Mods from
  the store and those of an rpak have no source and are never built, so whoever only plays needs
  no Rust. Without Cargo, `rune run` uses a component that is there, with a warning, while
  `rune pack`, whose result is given to others, fails.
- **Errors before starting**: a missing mod, or one whose `compat.rune` the project's
  requirement does not fit, is reported by the front before any runtime starts.
- **What is passed**: a file listing the resolved mods, each with its id, version and the
  absolute directory to load it from, named on the command line (as rustc's `--extern`,
  gathered in one file so the command line stays short however many mods there are). Its
  exact format is part of the contract (`rune_toolchain::ModList`), TOML:

  ```toml
  # Only for a project with scenes:
  scenes = "/home/me/.rune/cache/runs/.../scenes.json"   # absolute

  [[mod]]
  id = "physics"
  version = "1.2.0"
  dir = "/home/me/.rune/mods/physics/1.2.0-..."   # absolute
  entry = "physics.wasm"                          # the component, relative to `dir`

  # Only for a mod that takes a config:
  name = "@alice/physics"                         # the mod's own name
  config = "/home/me/.rune/cache/runs/.../config/physics.json"   # absolute
  ```

  The front reads, checks and converts the [configs](mod-config.md#passing-them-to-the-mod), and
  the runtime gives each mod its JSON as it is. It does the same with the [scenes](placing.md#passing-them-to-the-runtime),
  of which the runtime spawns `main`. `scenes`, `name` and `config` came after the first runtimes, which refuse a
  list with them.

  Mods are loaded in the order listed. The front writes it to a fixed path per project,
  `~/.rune/cache/runs/<hash of the project's absolute path>/mods.toml`, overwritten on every
  run and kept afterwards: never inside the project, which may be read-only (an unpacked
  rpak), and nothing piles up when `rune` is stopped. It is written to a temporary file and
  renamed into place, so that two runs of one project at once never leave half of it; the
  runtime reads it as it starts. The last resolution stays on disk, for debugging.
- **The library**: `rune`, embedded without a front, takes the resolved list in its options
  and resolves nothing itself; whoever embeds it resolves, or uses the front's resolution
  as a library.
- **While developing**: adding or changing a mod means resolving again and restarting the
  runtime. Swapping the list in a running runtime (hot reload) can be added to the contract
  later.

### Before 1.0

Until the [runtime is 1.0.0](#until-the-runtime-is-100), the contract stays at version 1 and may change
incompatibly; resolving mods in the front is such a change. From then on, any incompatible
change makes a new contract version, and fronts keep speaking the old ones for the runtimes
already released.

## Distribution

Runtimes are served, like rustup's toolchains, as static files separate from the registries:
a signed index and one archive per version and target. With no application behind them, they
cost nothing to serve and anyone can mirror them, in keeping with self-hosted registries.

To start with, they are hosted on GitHub:

```text
dist-index branch                   changes with every release
└── runtime/index.json              every version
    runtime/index.json.sig          its signature

GitHub Releases, tag v0.3.2         never changes once published
├── rune-runtime-0.3.2-x86_64-pc-windows-msvc.tar.gz
├── rune-runtime-0.3.2-x86_64-pc-windows-msvc.tar.gz.minisig
├── rune-runtime-0.3.2-aarch64-apple-darwin.tar.gz
└── ...

GitHub Releases, tag cli/v0.5.0     the front's archives and installers
```

The index changes with every release and releases never change, so they are kept apart.
The front and the runtime have versions of their own, so each has its own GitHub releases:
`v<version>` for the runtime and `cli/v<version>` for the front (see [Tags](#tags)).

```jsonc
{
  "format": 1,                       // so that the index itself can change
  "versions": [{
    "version": "0.3.2",
    "contracts": [1],
    "yanked": false,
    "targets": {
      "x86_64-pc-windows-msvc": {
        "file": "rune-runtime-0.3.2-x86_64-pc-windows-msvc.tar.gz",
        "sha256": "...",
        "size": 41234567
      }
    }
  }]
}
```

### Locations are not trusted, hashes are

The signed index names each archive by file name, SHA-256 and size, never by URL. Where
archives are downloaded from is the front's setting:

- By default, `https://dist.runeengine.org`, which holds no files: a Worker there reads
  the index from its branch, and each archive is redirected to its GitHub release (see
  [The domain](releasing.md#the-domain)).
- With `RUNE_DIST_SERVER=<base>`, a mirror at that URL.

Both are laid out alike: `<base>/runtime/index.json`, `<base>/runtime/index.json.sig` and
`<base>/runtime/<version>/<file>`, with `<file>.minisig` next to each archive.

A mirror can then copy the files as they are, without re-signing anything, and the project
can move off GitHub (to R2 or S3 behind a CDN) by publishing the same files elsewhere. The
index and the archives are asked for on the project's own domain, so they move by changing where
it redirects, and published fronts follow. An index signed with absolute GitHub URLs would tie
every mirror, and every published front, to GitHub.

`runeengine_toolchain` 0.1.0, and so the front 0.1.0, ask GitHub for archives themselves: the
releases stay there even after a move.

### Hosting on GitHub

- The front never calls the GitHub API (such as listing releases): unauthenticated, it allows
  60 requests an hour per IP address, which people behind one network quickly share. It only
  downloads the index and archives by URL.
- The repository stays public: downloading release assets of a private repository needs
  authentication.
- Releases are made immutable where GitHub allows it, so that published archives cannot be
  replaced. Maintainers can still delete releases; they never do (see
  [Keeping versions](#keeping-versions)).
- Artifact attestations (build provenance through Sigstore) can be added to releases. They
  complement the index signature, which is what the front checks.
- Release assets are limited to 2 GiB each, far above a runtime's size.
- GitHub outages, networks that block `objects.githubusercontent.com` and account problems
  are what `RUNE_DIST_SERVER` and mirrors are for.

### Archives

- An archive unpacks into one toolchain directory, with `toolchain.toml` next to
  `rune-rt(.exe)` at its top.
- `toolchain.toml` is never written by hand. Packaging writes it with
  `rune_toolchain::runtime_metadata(version, executable)`, the function the runtime itself
  prints it with for `--toolchain-metadata`: the same code, so the two cannot disagree.
  Packaging does not run the runtime to get it, because a runtime cross-compiled for another
  target cannot run on the machine that packages it. Only the executable's name depends on
  the target (`rune-rt` or `rune-rt.exe`).
- `toolchain.toml` is a copy of what the runtime knows about itself (its version, the
  contract versions it speaks and [what mods can require of it](mod-requires.md)), kept so that the front can read it without starting the
  runtime. The binary stays the authority: `--toolchain-metadata` is for runtimes that come
  without a `toolchain.toml`, such as linked local builds.
- `.tar.gz` on every platform, so that the front reuses the unpacking `rmod` already does
  with `flate2` and `tar`.

### Installing

`rune toolchain install`, or `rune run` when no installed version matches or a newer
matching one has been released (see [Newer releases](#newer-releases)):

1. Download the index (from `dist.runeengine.org`, or the mirror) and check its signature.
2. Pick the newest version that matches the requirement, is not yanked, has an archive for
   this target and speaks a contract version this front does. A yanked version is only
   picked when the requirement pins it exactly (`=0.3.2`).
3. Download the archive (from `dist.runeengine.org`, or the mirror) and check its size and SHA-256
   against the index.
4. Unpack it under a temporary name inside `toolchains/`, then rename it to `<version>/`.
   `Toolchains` ignores directories not named exactly as a version, so an interrupted
   install is never mistaken for a toolchain. Only regular files and directories at relative
   paths are unpacked, and the `toolchain.toml` inside must describe the version and
   contracts the index lists.

### Signing

- The index is signed, with ed25519 (minisign format, checked with `minisign-verify`).
  Archives are covered by the SHA-256 the signed index lists, so a compromised server or CDN
  cannot serve a modified runtime.
- Each archive is also signed on its own, with the same key, as `<archive>.minisig` next to
  it, for installing without the index (see [Mirrors and offline use](#mirrors-and-offline-use)).
  Its trusted comment, which the signature covers, says what it holds:
  `rune-runtime <version> <target>`. The front refuses an archive signed for another target
  and one whose `toolchain.toml` describes another version. Without the index, it cannot
  know that the version was yanked.
- The front embeds the public keys it trusts (`rune_toolchain::OFFICIAL_KEYS`), more than
  one so that keys can be rotated: a new key is added to fronts, and those fronts released,
  before anything is signed with it.
- There are two official keys. The primary signs releases, and lives only in the protected
  CI environment (with its password). The backup is kept offline, never in CI, its encrypted
  file and its password apart; it is used only if the primary is lost, or to replace it.
  Without a backup, losing the primary would leave every published front unable to check
  releases, including the front's own updates, until people reinstall it by hand.
- A backup does not help if the primary leaks: published fronts keep trusting it until a
  front without it is released and installed. Keeping the primary in the protected
  environment alone is what guards against that; TUF (below) would make it recoverable.
- `RUNE_DIST_TRUSTED_KEYS` adds public keys (base64, separated by commas or whitespace), for
  testing and for mirrors that publish their own builds. Whoever can set the front's
  environment can also replace the front, so this trusts no one new.
- TUF would also protect against older indexes being replayed and keys being compromised.
  It is not needed to start with; the index's format version leaves room for it.
- OS code signing: files the front downloads itself carry no Mark of the Web (Windows) or
  quarantine attribute (macOS), so SmartScreen and Gatekeeper do not check runtimes, and
  notarizing them is not required. They are still signed (Authenticode, Apple codesign) to
  avoid antivirus false positives. What people download with a browser (the front's
  installer, the rpak launcher) must be signed, and notarized on macOS.

### Supported platforms

Runtimes and fronts are built for recent systems only, to keep CI and testing small:

| Platform | Targets | Oldest supported | Built on |
|---|---|---|---|
| Linux | `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | glibc 2.43 (Fedora 44, Ubuntu 26.04) | a system with glibc 2.43, not newer: the build's glibc is the oldest it runs on |
| macOS | `aarch64-apple-darwin` only | macOS 27 (`MACOSX_DEPLOYMENT_TARGET=27.0`) | an Apple silicon runner |
| Windows | `x86_64-pc-windows-msvc`, `aarch64-pc-windows-msvc` | Windows 11 26H2 (September 2026) | a Windows runner |

- **Linux**: a binary needs a glibc at least as new as the one it was linked against, so
  it is built on a system with exactly glibc 2.43. Older systems are not supported:
  Debian 13 (2.41), Ubuntu 24.04 (2.39), and the Steam Linux Runtime 4.0, based on Debian 13,
  where the host's glibc is older.
- **Windows**: Windows 11 26H2, the release of 2026 for every machine. It is an
  enablement package over the 24H2 core, which 24H2 and 25H2 machines get through Windows
  Update. Nothing in the build enforces it (Rust's targets run on Windows 10 and later):
  older versions may run releases, but are neither tested nor supported. 26H1, which only
  ships on some new Arm machines and cannot move to 26H2, is newer and is supported.
- **macOS**: macOS 27 runs only on Apple silicon, so there is no Intel (`x86_64`) build;
  Intel Macs stop at macOS 26. GitHub's Intel runners end in 2027 anyway. Releases are not
  built for macOS [for now](releasing.md#macos-is-paused).
- **Raising the minimum** drops machines that ran a release before, so it is done only in a
  minor (or major) release, never in a patch release (see [Compatibility between
  releases](#compatibility-between-releases)). A project pinned to an older line keeps the
  platforms that line was built for.

### Building

- CI (GitHub Actions) builds a matrix of targets: Windows x64 and arm64, Linux x64
  and arm64, and macOS arm64, which is [paused](releasing.md#macos-is-paused) (see [Supported
  platforms](#supported-platforms)).
- With `--profile dist` and without the runtime's `dev` feature, which is off by default:
  `rune` has no default features, and crates turn `dev` on only when asked (`--features dev`,
  for local builds of the runtime).
  `dev` also turns on wasvy's `devtools` (Bevy's remote protocol served over HTTP, for the
  wasvy CLI). wasvy 0.0.11 enables them anyway, through its own dependency on
  `wasvy_runtime` with default features, so distributed runtimes still contain that code
  until wasvy depends on it without them. They do not start the server, which wasvy only
  starts in builds with debug assertions, but log a warning that the feature is unused.
- Linux builds run on a system with glibc 2.43 (such as a Fedora 44 or Ubuntu 26.04 image),
  so that they need nothing newer. The system libraries Bevy needs (ALSA, udev, ...) are
  documented. macOS builds set `MACOSX_DEPLOYMENT_TARGET=27.0`.
- Packaging is a Rust step of the workspace, [`cargo xtask`](../../crates/xtask), that
  depends on `rune_toolchain`, the code fronts install with:
  - `package-runtime`, once per target, after OS code signing (which changes the
    executable): writes `toolchain.toml` with `runtime_metadata`, packs it with the
    executable into a reproducible archive (sorted entries, no times or owners), and writes
    the archive's file name, SHA-256, size and contracts for the index next to it
    (`<archive>.json`), the contracts coming from the same `toolchain.toml`.
  - Where the build runs natively, `package-runtime --check` also runs the runtime with
    `--toolchain-metadata` and checks that it describes itself as packaged, which catches an
    archive packed with the wrong executable.
  - `publish-index`, once all targets are packaged, in a checkout of the `dist-index` branch:
    reads the published index there and checks its signature as a front does, with
    `rune_toolchain`'s `index` feature (the index, its checks and selection, without
    network), adds the new version (refusing one already published: versions are never
    replaced), and signs the result. It also signs each archive (`<archive>.minisig`), to be
    uploaded with it. `yank` marks a version yanked, or no longer with `--undo`, and signs
    again. CI passes both `--official`, which refuses a key fronts do not trust.
  - `keygen` makes a signing key; keys are encrypted with a password from
    `RUNE_DIST_KEY_PASSWORD`, never asked for, so the tasks run in CI.
- Every archive is uploaded to the release, which is then published, and the index on
  its branch is replaced last, so that the index never lists something that cannot be downloaded
  yet. The signing key and its password are secrets of a protected CI environment.

### Keeping versions

- Published runtimes are never deleted, and neither are the releases holding them:
  published games depend on them. GitHub Releases cost nothing; after a move, storage
  without egress fees (R2) keeps that affordable.
- A broken version is yanked in the index: no longer picked for new installs, still
  downloadable for projects that pin it exactly (`=0.3.2`). A machine that already has it
  stops picking it once it sees the index again, and installs the release replacing it (see
  [Newer releases](#newer-releases)).
- A runtime with Bevy is tens of MB; `gc` keeps disk use in check on each machine.

### Removing unused versions

`rune toolchain gc` removes the installed releases that no requirement it knows of would pick:

- **Known requirements**: the front remembers each project it runs, by directory, in
  `toolchains/projects.toml`, with the requirement it had. The rpak launcher will remember the
  rpaks it opens the same way. gc reads each project's `rune.toml` again, so a requirement
  changed since the last run counts as it is now; it uses the remembered one when the file
  cannot be read, and forgets a project whose `rune.toml` is gone.
- **What is kept**: for each requirement, the release it would pick (see [Newer
  releases](#newer-releases) for yanked ones, as the cached index lists them), and the one a
  project without a requirement would pick, the newest. Everything else installed goes,
  including releases this front cannot start; linked toolchains are never touched.
- **Unknown projects**: a project never run on this machine, or only from a directory that
  has since moved, is not known. Running it again installs what it needs: published
  runtimes stay downloadable.
- `rune toolchain gc --dry-run` says what it would remove. gc only runs when asked.

### Mirrors and offline use

- `RUNE_DIST_SERVER` points the front at a mirror (see
  [Locations are not trusted, hashes are](#locations-are-not-trusted-hashes-are)). The index
  is signed and archives are checked against it, so a mirror needs no trust.
- A mirror may be a directory: `RUNE_DIST_SERVER=file:///path/to/mirror` reads the same
  layout from disk, for machines without network access.
- `rune toolchain install --from <archive> [--sig <signature>]` installs from local files,
  for machines without network access and offline rpaks: the archive and its own signature
  (`<archive>.minisig` by default), with no index.

### The front

The front is released under a version of its own (see [Crate versions](#crate-versions)), and
installed with an install script, like rustup-init. `dist` (formerly cargo-dist) generates its
CI, archives and installers; see [The front](releasing.md#the-front) in Releasing. winget and
Homebrew may follow.

Its self-update, once it exists, is to use the same signing machinery and keys as runtimes. The
runtime index is Rune's own format, read by the front, and is defined here.

## Where this does not apply

Platforms that do not allow downloading executables (iOS, consoles, some stores) cannot use
toolchains: there the rpak launcher has one runtime, which must run rpaks made for older
versions. Toolchains do not remove the need for a stable, versioned host API for mods; they
only let desktop machines run releases side by side.

## Compatibility with registries

This holds from 1.0.0 of the runtime on, [not before](#until-the-runtime-is-100).

The front is auto-updated, so registries may drop support for old clients on their write
endpoints (publish, yank, scopes, tokens) after a breaking change. This needs, from the
first version of the API:

- the client sending its version with every request, and
- a dedicated error code for a client that is too old, with a message telling people to
  update.

The read endpoints (index and download) change as rarely as possible, since lockfiles and old
projects depend on them, and keep their old format alongside a new one when they must change.
Registries are self-hosted and may lag behind, so a new front must also keep working with
older registries for a while.

## Crate versions

Every crate writes its version in its own manifest. Every crate is published on crates.io,
or will be once it is implemented, except the runtime, the rpak launcher, the registries and the
library they share (see [Before publishing](#before-publishing)), the crates of the [web
prototype](web.md), and `xtask`, which only serves this repository. The
crates are versioned by what they are released as, since the front, runtimes and
registries move at different speeds:

| Release | Crates | Pace |
|---|---|---|
| Runtime (the Rune version) | `runeengine`, `bevy_rune`, `runeengine_runtime` | Pinned by projects; changes slowly, per [Compatibility between releases](#compatibility-between-releases) |
| Front | `runeengine_cli` | Auto-updated; released often |
| rpak launcher | `runeengine_rpak_launcher` | Updated on players' machines, at the pace of the launcher |
| Registries | `runeengine_rmod_registry`, `runeengine_rpak_registry`, `runeengine_accounts_server`, `runeengine_accounts_api`, `runeengine_registry_core` | Upgraded by each self-hoster at their own pace |
| Each on its own | `runeengine_manifest`, `runeengine_rmod_manifest`, `runeengine_rpak_manifest`, `runeengine_rmod_api`, `runeengine_toolchain`, `runeengine_rmod`, `runeengine_rpak`, `runeengine_rpak_site`, `runeengine_scribe*`, `runeengine_rmod_client`, `runeengine_rpak_client` | Whenever they change; see [Shared crates](#shared-crates) |

- Crates within a release share its version and move in lockstep.
- **The rpak launcher is a release of its own**, although it is a front too (see
  [The rpak launcher](#the-rpak-launcher)): it is for players, not people making projects, and is
  installed and updated in its own way. Joined to the front's release, a fix to the
  command line would ship a new launcher to every player, and a change to the launcher's screens a
  new command line. Mod resolution (`scribe*`, `rmod_client`) and browsing rpaks
  (`rpak_client`), which both fronts use, are shared crates for that reason.
- With one version for all, a fix to the front alone would publish a new Rune version that
  changes nothing in the runtime, and projects' `compat.rune` would follow releases
  of the command line.
- Compatibility between releases is never judged from crate versions but from the versions
  of what passes between them, each numbered on its own: the front to runtime contract
  (`rune_toolchain::Launch`), the runtime index (`format`), the registry API (`/api/v1`,
  `rmod_api`), the mod host API (the WIT package), and the formats of `rune.toml`,
  `rune.lock`, rmods and rpaks.
- Crate versions guard something else: the Rust API of each crate, for whoever depends on it
  from crates.io, including released versions of this workspace's own crates.

### Keeping releases in lockstep

`[workspace.package]` gives no version: every crate writes its own in its `Cargo.toml`.
Cargo lets only one version be inherited from there, so it could serve one release at
most, and the root's version would then look like the whole workspace's while it was that
one release's. Nothing in Cargo keeps the crates of a release equal; a check in CI does:

- **Where releases are named**: each crate says which release it belongs to, in its own
  manifest (`[package.metadata.rune] release = "front"`): `runtime`, `front`, `rpak_launcher`
  or `registries`, or `own` for the [shared crates](#shared-crates) and those of the [web
  prototype](web.md), which are not released. That is the one list.
  `cargo-release` will group crates too (`shared-version = "<release>"`, see
  [Publishing](#publishing)); once it is configured, the check is to compare its groups
  with this list instead of keeping a second one by hand.
- **What it refuses**: crates of one release with different versions; a crate that names
  no release, so that a new crate cannot be added without choosing one; and a release
  unknown to the check. Crates that are not published but belong to a release, such as
  `runeengine_runtime`, are checked like the others; only `xtask` is skipped.
- **How it runs**: `cargo xtask check-versions` reads every manifest with `cargo metadata`,
  and runs in CI with the lints, on every pull request.
- **What it adds**: the publishing tool already bumps a release's crates together, so the
  check mostly catches a version edited by hand. It does not overlap with
  `cargo-semver-checks`, which fails only when a version rises too little for a change;
  a crate that rises with its release while unchanged is never refused there.
- **What is left**: comparing the groups of `cargo-release`, which is not configured yet.

### Shared crates

The crates used by more than one release each keep a version of their own, under strict
semantic versioning:

- **Why semver matters**: a published crate names its dependencies by a range (`^0.3`), and
  `cargo install` without `--locked` picks the newest version in it. A breaking change
  published as a compatible one would break the build of releases already published.
- **Why not join one release**: they are not shared by the same releases. `rune_manifest`
  is used by the front and registries, `rmod_api` by the front and registries, `rune_toolchain` by the
  front and runtimes. Joined to one release, a fix to any of them would wait for, or force,
  a release of that one.
- **Dependencies inside the workspace** name both the path and the version
  (`{ path = "...", version = "0.3" }`), so that they build from the workspace and publish
  with a range. Each crate sets its own version; the crates of a release set the same.
- **Checked in CI**: `cargo-semver-checks` runs on pull requests and fails when a change
  breaks a crate's API without the version saying so. Formats are guarded on their own:
  the inputs of each release (`rune.toml`, `rune.lock`, the index, the contract's command
  line) are kept as test fixtures, and newer code must still read them, once the
  [runtime is 1.0.0](#until-the-runtime-is-100).
- **Publishing**: see [Publishing](#publishing).
- Before 1.0, a breaking change raises the minor version (0.3 to 0.4), as Cargo reads it.
- **From 0.1.0, not 0.0.1**: Cargo takes every 0.0.x for a breaking change, so that a fix to
  `rmod_manifest` alone would need a release of every crate that uses it, up to the front. The
  front starts at 0.1.0 too. The runtime keeps its 0.0.x, which mean just that (see
  [Compatibility between releases](#compatibility-between-releases)).

### Publishing

Versions are bumped with `cargo-release`, by hand, one release or shared crate at a time;
crates are published from CI.

- **Bumping**: `cargo release version <level> -p <crates>` raises a release's crates
  together (they share one `shared-version` group), and `cargo release replace` updates
  its [changelog](#changelogs). The result is committed like any change, before the
  release: for the runtime, on its [release branch](releasing.md#branches). The level
  (`patch`, `minor`) is chosen by whoever releases; `cargo-semver-checks` refuses one that
  is too low.
- **Publishing**: the runtime's workflow publishes the runtime's crates, and a workflow of
  its own, `crates.yml`, the front and shared crates (see [Publishing the front and shared
  crates](releasing.md#publishing-the-front-and-shared-crates)). Both run
  `cargo publish` in dependency order, with crates.io trusted publishing (OIDC): a
  short-lived token from `rust-lang/crates-io-auth-action`, so that no API token is stored.
  For the runtime, that is the release workflow that builds, signs and adds the version to
  the index, so that a version reaches crates.io in the same run as its executables. A run
  that stops part way is run again, skipping crates already published once it has checked
  they are the same; see [Publishing crates, and running it
  again](releasing.md#publishing-crates-and-running-it-again).
- **Why not `release-plz`**: it opens one release pull request for every crate changed
  since its last release. Releases here move at different paces, and releasing the front
  alone would mean editing that pull request each time. It also publishes on its own, apart
  from the runtime's release workflow, so crates.io and the executables could get a version
  at different times. Its other strengths are the level and changelog drawn from commits:
  `cargo-semver-checks` covers the level, and changelogs are written by hand (see
  [Changelogs](#changelogs)).
- **When this could change**: once the front is released often and with little to decide
  by hand, `release-plz`'s flow may cost less for that release alone.

### Tags

Each release is tagged with a prefix of its own; [shared crates](#shared-crates) are not tagged.
Every tag is annotated, and signed in CI with a key for tags alone, once a maintainer approves.
The runtime's is made [during its release](releasing.md#signing-the-tag) and checked by the
workflow that publishes it. The front's is made [before its
release](releasing.md#releasing-the-front), once the crate is on crates.io, on the commit it was
published from, and is checked too. No workflow reads the others yet:

| Release | Tag | GitHub release |
|---|---|---|
| Runtime | `v<version>` | Yes: the archives and their signatures |
| Front | `cli/v<version>` | Yes, after 0.1.1: archives and installers (see [The front](releasing.md#the-front)) |
| rpak launcher | `rpak-launcher-v<version>` | Once the launcher is distributed |
| Registries | `registries-v<version>` | Yes: what self-hosters read to upgrade |

- **The runtime keeps `v`**: what people call Rune 0.3 is the Rune version, the runtime's,
  and it is the release the repository's releases page leads with.
- **Not `rune` for the front**: beside the runtime's `v`, it would leave unclear which is the
  Rune version; `cli` names the command line. With `/` and not `-`, since that is what dist
  reads. `cli-v0.1.1` was made before dist was used, and stays, since no tag can be deleted.
- **None for shared crates**: they matter to people depending on them from crates.io, where a
  package already names the commit it was published from, in its `.cargo_vcs_info.json`, and
  the [changelog](#changelogs) says what changed. There are many of them: a tag for
  each version would tell nobody more, and bury the other tags. What is lost is a
  signature on that commit. `runeengine_toolchain-v0.1.1` was made before this
  was settled, and stays, since no tag can be deleted.
- **No prefix starts with `v`**, so the runtime's workflow, which looks for `v<version>`,
  never takes another release's tag for its own.
- **Protected together**: one tag ruleset on every tag (see
  [Setting up the repository](releasing.md#setting-up-the-repository)), so that a new
  prefix needs no new rule.

### Changelogs

Changelogs are written by hand, in the pull request that makes the change, one per release
and one per shared crate, in `changelogs/` at the root: `runtime.md`, `front.md`,
`rpak_launcher.md`, `registries.md`, and `<crate>.md` for each shared crate (`rmod_api.md`, ...). Crates of one
release share a version, so a changelog for each of them would repeat itself.

- **Why not drawn from commits**: commit messages are written for the people working on
  this repository, even as [conventional commits](../../CONTRIBUTING.md); one commit often touches several
  releases, which paths do not split cleanly; and each release is read by different people:
  the runtime by game developers, the front by people using the command line, the rpak launcher
  by players, registries by self-hosters, shared crates by people depending on them from crates.io.
- **Format**: [Keep a Changelog](https://keepachangelog.com/): `Added`, `Changed`,
  `Fixed`, `Removed`, under `## Unreleased` until the release, when `cargo release replace`
  turns it into the version and date and opens a new `## Unreleased`.
- **What must be in it**: any change to the numbers compatibility is judged by (see
  [Crate versions](#crate-versions)): the contract, the index `format`, the registry API,
  the WIT package, and the formats of `rune.toml`, `rune.lock`, rmods and rpaks, each with
  its new number. A registries entry also says whether it migrates the database or changes
  configuration, with what self-hosters must do to upgrade.
- **Release notes**: the release workflow takes the version's section from the changelog
  for the draft GitHub release, so it is read once more before the release is published.
- **Not enforced in CI**: requiring an entry would get in the way of changes to CI or
  documentation. Before a release, `git log <last tag>..HEAD -- <the release's crates>`
  serves as the list to check the changelog against. For a shared crate, which has no tag,
  the commit of its last version is in its package:

  ```sh
  curl -fsSL https://static.crates.io/crates/<package>/<package>-<version>.crate |
      tar -xzO <package>-<version>/.cargo_vcs_info.json
  ```

### Before publishing

What was settled before the first crates reached crates.io, and holds for new ones. The
manifests are ready: a crate is published unless its own says `publish = false`, so a new
crate that is not to be needs that line. The first publish itself is a
procedure of its own: see [Publishing crates for the first time](releasing.md#publishing-crates-for-the-first-time).

**Ready in the manifests**

- **Descriptions**: every crate has one, which crates.io requires.
- **Versions of workspace crates**: `[workspace.dependencies]` gives each of them a
  `version` beside its `path` (see [Shared crates](#shared-crates)), which
  `cargo publish` requires.
- **License texts**: `cargo package` takes only what is inside a crate's directory, and both
  licenses ask for their text to go with every copy, so every crate keeps copies of
  `LICENSE-MIT` and `LICENSE-APACHE`; copies rather than links, which cannot be relied on
  on Windows. CI checks that they are the root's
  ([`check-crates.sh`](../../.github/scripts/check-crates.sh)).
- **`rust-version`**: every crate declares the Rust version it needs, from
  `[workspace.package]`, so that whoever depends on it gets a clear error with an older one,
  and resolver 3 picks dependencies that build with theirs. It is the version in
  `rust-toolchain.toml`, raised in the same commit; the same CI check compares them.
  Raising it is released as a patch version, not as a breaking change: whoever builds with
  an older Rust keeps getting the last versions that declare it, since resolver 3 picks by
  `rust-version`, and nothing in the API changes. It still goes in each changelog.
- **docs.rs**: `runeengine` and `bevy_rune` build Bevy, and through wasvy, wasmtime; docs.rs
  builds them for one target (`[package.metadata.docs.rs] targets`) rather than its default
  several. If they still run into its limits on build time or memory, their features are
  narrowed there too.
- **READMEs**: crates.io and docs.rs show a crate's README without the rest of the
  repository, so READMEs link with absolute URLs
  (`https://github.com/runeengine/rune/tree/main/crates/...`, `blob/main/...` for a file),
  never relative ones; the same CI check refuses a relative link. They point at `main`, not
  at the released version: a README that names another crate or a design note shows what
  it is now.

**What is not published**

The runtime, the rpak launcher and servers say `publish = false` in their own manifest:
`runeengine_runtime` (`rune-rt`), `runeengine_rpak_launcher`, `runeengine_rmod_registry`,
`runeengine_rpak_registry`, `runeengine_accounts_server` and `runeengine_scribe_cli`; and
`runeengine_registry_core` and `runeengine_accounts_api`, the libraries these servers share.
Published, they could be installed with `cargo install`,
and a `rune-rt` installed so is outside what the front manages and cannot be chosen by a
project; registries are run from their own builds by self-hosters. `rmod_registry` has a
library too, but only for `runeengine_rmod_registry_worker`, which runs it on Cloudflare
Workers and is not published either, and for tests to start one; it is not meant to be built
on by others. The same goes for `accounts_server` and `runeengine_accounts_server_worker`;
`runeengine_worker_common`, which both Workers share, is not published either. `registry_core` and `accounts_api` are built on by the servers alone, so
published they would be crates of the registries' release that nothing else on crates.io uses,
with an API to keep under semver for no one. They still belong to a release, whose version they
take (the runtime's is the Rune version), so the
[lockstep check](#keeping-releases-in-lockstep) covers them too.

- **Their place in `[workspace.dependencies]`**: an unpublished crate that other crates use
  is named there without a `version`, so that, used as a dev-dependency (`rmod_client`'s
  tests start an `rmod_registry`), it is dropped when they are packaged instead of
  stopping them.
- **A dev-dependency on another release's crate** is named by its path alone too, in the
  crate that uses it: `runeengine` uses `scribe` in an example, and with a version, a runtime
  release would first need that version of `scribe` on crates.io.
- **The front**: `runeengine_cli` (`rune`) has a library and is published, so the front can
  be installed with `cargo install` too, besides its installers (see
  [The front](releasing.md#the-front)).

Crates not implemented yet say `publish = false` too, until they have something to offer:
`runeengine_rpak_client`, and `runeengine_rpak_app`, which keeps the name of the domain rpak.app in this
repository alone. A crate published only to hold its name is the name squatting crates.io's usage policy forbids.
Each is published in the change that gives it its first real content, by removing that
line, and is then a [shared crate](#shared-crates) like the others of its row.

**Checked in CI**

Every pull request packages each crate that is published and builds it from its package, so
that what only publishing would find (a dependency without a version, a file outside the
crate) fails before a release; see [Checking crates](releasing.md#checking-crates).

**Public dependencies**

`cargo-semver-checks` compares a crate's own code with its last published version. A
dependency whose types are part of a crate's API breaks that API when its own major version
rises (its minor version, before 1.0), while the crate's code is unchanged, and the check
does not see it. So raising such a dependency to a version that breaks raises the crate's
minor version too (before 1.0; its major after), and the pull request says so in the
[changelog](#changelogs). Dependabot's pull requests that raise one of them are not merged
without a release of the crates that expose it.

The dependencies that are part of each crate's API, from what its public items name, impl
or re-export:

| Crate | Public dependencies |
|---|---|
| `bevy_rune` | `bevy` (`RunePlugin` implements `Plugin`) |
| `runeengine` | `bevy` (`Rune::run` returns `AppExit`) |
| `runeengine_rmod_api` | `semver`, `jiff`, `serde` |
| `runeengine_rmod_manifest` | `semver`, `serde`, `serde_json` |
| `runeengine_rpak_manifest`, `runeengine_manifest` | `semver`, `serde`; `serde_json` (`RuntimeTables::get`) |
| `runeengine_toolchain` | `semver`, `serde` |
| `runeengine_rmod` | `serde_json`; `semver` (through types re-exported from `rmod_manifest`) |
| `runeengine_rmod_client`, `runeengine_scribe_resolver`, `runeengine_cli` | `semver` |
| `runeengine_rpak_site` | `semver`, `serde`, `toml` |
| `runeengine_rpak` | `serde_json` (through `config_to_json` of `rmod_manifest`) |
| `runeengine_scribe` | `semver`, `serde`; `clap` with `cli` |

- Crates not published yet and not in the table (`rpak_client`) join the table when they are.
- The workspace crates a crate exposes are left out: they follow the same rule through
  their own versions.
- `wasvy` is not in the API of `bevy_rune` today; raising it changes what mods can call,
  which the mod host API's own version says. It joins the table if a type of it is
  exposed.
- The list is kept by hand, in the pull request that exposes a dependency or stops
  exposing it. Should it drift, `cargo public-api` can list what each crate exposes.

**`cargo-semver-checks`**

It compares against the version on crates.io, so it checks nothing for a crate that is not
there yet. Building rustdoc JSON for the crates that depend on Bevy and wasmtime also costs
CI time; it may run only when those crates change.

**The first publish**

- **A token, once**: trusted publishing is set up for crates that already exist, so the
  first version of each crate is published with an ordinary API token, scoped to publishing
  new crates and revoked right after.
- **A rate limit**: crates.io takes five new crates at once, then one every ten minutes, so
  publishing every crate at once stops partway and is run again for the rest.
- **Names**: until published, a `runeengine_*` name can be taken by anyone. The first
  publish did not wait for a first release with much in it, but took only crates with
  real content; crates not implemented yet wait (see [What is not published](#before-publishing)).
  That one of their names is taken meanwhile is a risk accepted: the `runeengine_` prefix
  makes it unlikely, and a crate could still be renamed before its first publish.
- **Owners**: a GitHub team of the organization owns every crate alongside a person, so
  that losing one account does not lose the crates.

**Yanking**

A runtime version yanked from the runtime index is yanked on crates.io too, and unyanked
with it: the first by the `yank` workflow, the second by hand right after, since crates.io
takes no token from trusted publishing for it (see [Yanking](releasing.md#yanking)). Other
releases and shared crates have no index, and are yanked on crates.io alone.

### Package names

crates.io has no namespaces, and `rmod`, `rpak`, `scribe` and `scribe-cli` (the same name
as `scribe_cli` to crates.io) belong to unrelated crates there. So packages are named
`runeengine_*`, the free names included, so that names stay consistent and no unrelated
crate can take one later: `runeengine_rmod`, `runeengine_scribe`, and so on; `runeengine`
itself is the runtime library. Each keeps its library name (`[lib] name`: `rmod`,
`scribe`, ...), its binary names (`rune`, `scribe`, `rune-rt`, `rmod_registry`, ...) and
its directory under `crates/`, so code, commands and paths did not change; only `cargo -p`
takes the package name. Elsewhere, design notes and READMEs call crates by their library
names.

Two exceptions:

- `bevy_rune`, the Bevy plugin, follows Bevy's convention for plugin crates (`bevy_*`), so
  that people building Bevy apps find it where they look for plugins. The name is free on
  crates.io, and taking it keeps it from unrelated crates as well.
- `xtask` is not published and keeps its name.

### License

Every crate is `MIT OR Apache-2.0`, set once as `license` in `[workspace.package]`, with the
texts in `LICENSE-MIT` and `LICENSE-APACHE` at the repository root: Rust's and Bevy's
convention, so that Rune's crates combine with the rest of the Bevy ecosystem on its own
terms, and users take whichever of the two suits them. Dependencies are held to permissive
licenses too, apart from the exceptions `deny.toml` names (see
[Releasing](releasing.md#ci)).
