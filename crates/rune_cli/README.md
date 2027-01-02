# rune_cli (`runeengine_cli`)

The `rune` command-line tool. The package is named `runeengine_cli`; the library is `rune_cli`
and the binary is `rune`.

## Commands

- `rune new PATH [--name NAME]`: starts a project in the new directory `PATH`: a `rune.toml`, an
  empty `assets` and a `.gitignore`. It is named as the directory unless told otherwise, by the rules for names of mods, has no
  mods yet, and its `compat.rune` is the newest installed runtime, or left out when there is
  none.
  - `--template REPOSITORY [--dir DIR] [--tag TAG]` copies the project in a Git repository
    instead, with the `git` command: `OWNER/REPO` is on GitHub, and anything else is a URL or path
    for Git, such as `./template`. `TAG` can also be a branch; without it, the default branch is
    copied. The project, with its `rune.toml`, is in `DIR` of the repository, or else at its root;
    on GitHub, `OWNER/REPO/DIR` says the same. Nothing outside of `DIR` is copied, so a template
    with a mod given by a `path` that leads out of it is refused. Only the project's name in it is changed, and
    its title removed: its `compat.rune` stays, as what the template was made for. The history and submodules are
    left out, and nothing of the template is run; `rune run` builds its mods, so see `--no-build`
    there for templates you do not trust.
- `rune init [PATH] [--name NAME]`: the same in a directory that is there (default: the current
  directory). Its files are kept; one with a `rune.toml` is refused.
- `rune [+TOOLCHAIN] run [PATH] [--minimal | --web] [--offline] [--no-build] [-- ARGS...]`: runs the Rune project
  in `PATH` (default: the current directory), with a toolchain's runtime started as a
  separate process (see [`rune_toolchain`](https://github.com/runeengine/rune/tree/main/crates/rune_toolchain)). `ARGS` are the project's own,
  passed on to the runtime as given; mods cannot read them yet. With `--minimal` there is no window, and a project that
  shows an image ends with an error. If the runtime, or `--minimal`, lacks what a mod
  [requires](https://github.com/runeengine/rune/blob/main/docs/design/mod-requires.md), it is not started.
  - First it downloads the mods missing from the store, as `rune scribe install` does
    (locked ones from the registry `rune.lock` names, new ones from `RUNE_REGISTRY`), and
    updates `rune.lock`; nothing is fetched when the store has them all, nor with
    `--offline`. Then it resolves the project's mods, from the project and the mod store as
    `rune.lock` pins them, checks their `compat.rune`, and gives the runtime the list
    (`--mods`), written
    to `~/.rune/cache/runs/<hash of the project path>/mods.toml` and overwritten on every
    run; the runtime resolves nothing. A mod that cannot be found or downloaded stops it
    before any runtime starts.
  - Before resolving, it builds the mods given by `path` that have a `Cargo.toml`, as
    `rune scribe build` does; Cargo compiles only what changed, and downloads nothing with
    `--offline`. One that cannot be built stops it. Without Cargo, a component that is there is
    used, with a warning. `--no-build` uses the components as they are. Building runs code of the
    mod and its dependencies outside of the runtime (`build.rs`, procedural macros), as
    `cargo build` does: use `--no-build` for projects you do not trust.
  - With `+TOOLCHAIN`, an installed version (`+0.4`, the newest matching one) or a linked
    toolchain (`+dev`), as given.
  - Without it, the newest installed version that matches the project's `compat.rune`
    in `rune.toml` (any version when it has none), skipping yanked ones while another
    matches. Linked toolchains are only used by name.
  - Before that, it looks for a newer matching release in the distribution server's index,
    downloaded at most once a day and cached in `toolchains/index/`, and offers to install
    it, or one when nothing installed matches. Looking takes at most 5 seconds and never
    stops the project from running; `--offline` (or `RUNE_OFFLINE=1`) skips it, still using
    the cached index, if any, to skip yanked releases.
  - `RUNE_TOOLCHAIN_INSTALL` says whether it installs: `ask` (the default: on a terminal it
    asks, elsewhere it only says what is available), `always` or `never`.
  - `PATH` can be an rpak (`game.rpak`) instead of a project directory. It is checked and
    unpacked to `~/.rune/cache/rpaks/<SHA-256 of the archive>`, once, and runs with the mods it
    bundles: neither the mod store nor a registry is used. The directory is kept until
    `rune rpak` removes it.
  - `--web` runs it in a browser: experimental, with a toolchain that has `web/rune-web-server`,
    which no release does yet (see
    [`docs/design/web.md`](https://github.com/runeengine/rune/blob/main/docs/design/web.md)).
  - A project with `html` in `[compat]`, and not `rune`, has a web export of another engine, such
    as Godot, in its `assets`. It is served on this machine and opened in the browser, without a
    toolchain (`RUNE_WEB_OPEN=0` only says where). Experimental (see
    [`docs/design/web-exports.md`](https://github.com/runeengine/rune/blob/main/docs/design/web-exports.md)).
    With `RUNE_HTML_ENGINE=<directory>` it has a window of its own instead, on Linux, in an engine that has to
    be [built](https://github.com/runeengine/rune/tree/main/crates/rune_html) for now; `--web` then still
    takes the browser. Saves are kept by the browser or in `~/.rune/html`, by the directory of the project. For an rpak it is remembered in
    `~/.rune/html` which saves it has; if another file of the same name was run before, it asks whether
    to continue with the saves of that one.
  - The project's directory and requirement are remembered in `toolchains/projects.toml`,
    for `rune toolchain gc`.
- `rune pack [PATH] [--output FILE] [--offline] [--no-build]`: packs the project in `PATH` (default: the
  current directory) into an [rpak](https://github.com/runeengine/rune/tree/main/crates/rpak),
  `<name>-<version>.rpak`, or `<scope>-<name>-<version>.rpak`, in the current directory by default, replacing the one there. It has
  the project's `rune.toml`, `rune.lock`, `assets` and mods, which are
  resolved, downloaded, built and checked as `rune run` does, except that without Cargo, mods
  written in Rust are only packed with `--no-build`. Assets named by
  [`.rpakignore`](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#assets) and hidden
  files are left out; it says how many, and with `--debug`, which.
- `rune rpak <command>`: looks into an rpak, and manages those `rune run` unpacked. The `.rpak`
  files themselves are never touched, and running one again unpacks it again.
  - `inspect FILE [--files]`: check an rpak as `rune run` does and show its project, the runtimes
    and versions it works with, its size, hash, mods, assets and what its mods
    [require of the runtime](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#runtimes), and with `--files`, every file. It is
    neither unpacked nor run. The sources of its mods are what its `rune.lock` says: nothing
    proves them.
  - `list`: name, version, start of the hash and size of each.
  - `remove RPAK...`: `RPAK` is `NAME` (every version), `NAME@VERSION`, or the start of a hash.
  - `clean [--dry-run]`: remove all of them.
  - One that is running is not removed.
- `rune scribe <command>`: mod package management. The commands are defined in
  [`scribe`](https://github.com/runeengine/rune/tree/main/crates/scribe) and shared with the standalone `scribe` binary.
- `rune toolchain <command>`: runtimes kept side by side under `~/.rune/toolchains` (or
  `$RUNE_HOME/toolchains`).
  - `list`: installed and linked toolchains, marking the one the project in the current
    directory would use and those the cached index marks yanked, or saying that none
    matches.
  - `install REQUIREMENT`: download and install the newest runtime matching `REQUIREMENT`
    (`0.3`, `=0.3.2`) from the distribution server. The index is downloaded every time, and
    cached for `rune run`. `RUNE_DIST_SERVER` names a mirror
    (`https://...` or `file://...`), and `RUNE_DIST_TRUSTED_KEYS` adds public keys trusted to
    sign its index, besides the official ones built into `rune`.
  - `install --from ARCHIVE [--sig SIGNATURE]`: install a runtime archive from local files,
    without network, checked by its own signature (`ARCHIVE.minisig` by default) against
    the same trusted keys.
  - `link NAME DIR`: use the local build of `rune-rt` in `DIR` as the toolchain `NAME`.
  - `unlink NAME`: forget a link; the build is kept.
  - `remove VERSION`: remove an installed toolchain.
  - `gc [--dry-run]`: remove the installed toolchains that no project run so far would pick
    (each project's requirement as its `rune.toml` says now), keeping the newest, and forget
    projects whose `rune.toml` is gone. Linked toolchains are kept.
- `rune config new MOD [--project DIR] [--offline]`: writes `config/MOD.toml`, with every value the mod
  takes as a comment, by the schema of its config. `MOD` is what `rune.toml` calls the mod. A file that is there is
  kept, which is an error. The first line, `#:schema`, is for text editors: it names a copy of the schema in
  `.rune/schemas`, which this, `rune run` and `rune pack` keep up to date. `.rune` can be deleted, and has a
  `.gitignore` for itself.
  - Scenes have a schema too, one for all in the project: `#:schema ../.rune/scene.schema.json`. It is written if
    there is a directory `scenes`.
- `rune config show [MOD] [--project DIR] [--offline]`: prints what each mod gets as its config, or only `MOD`, by
  what `rune.toml` calls it or by its own name, such as `@bob/pathfinding`. Next to each value is where it is from:
  a file of the project, or a mod that depends on that one, and the mods that passed it on. Values that nobody
  writes are not there. If a config is not valid, it then fails as `rune run` does.
- `rune self uninstall [--yes] [--keep-data] [--dry-run]`: undoes what Rune's installers did: removes the executable, what
  they added to `PATH` (lines in shell profiles, or the user's `PATH` on Windows) and their
  receipt. It asks first, then whether to delete the runtimes, mods, credentials and saves of games in `~/.rune`
  too (yes by default). `--yes` does both without asking; `--keep-data` keeps them. Files there
  that are not Rune's always stay.
  - `--dry-run` only says what would be removed, as if every question were answered with yes.
  - Only the executable named by the installers' receipt is removed. For any other, it removes
    nothing and fails, saying what to run instead: the package manager is guessed from where
    the executable is (Cargo, Homebrew, winget, Scoop, Chocolatey, mise, asdf, Nix, Snap,
    MacPorts, and the system's on Linux).

Global options: `-c/--config`, `-d/--debug`, `-q/--quiet`.

## Building

`rune` does not depend on Bevy or the [`rune`](https://github.com/runeengine/rune/tree/main/crates/rune) runtime, so it builds in seconds and
is distributed on its own. Projects run with a toolchain; to run them with a local build of
the runtime, link it once and name it:

```sh
cargo build -p runeengine_runtime --features dev
cargo run -p runeengine_cli -- toolchain link dev target/debug
cargo run -p runeengine_cli -- +dev run path/to/project
```

The runtime's `dev` feature turns on Bevy's debugging aids; see
[`rune_runtime`](https://github.com/runeengine/rune/tree/main/crates/rune_runtime).
