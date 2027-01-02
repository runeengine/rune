# xtask

Release tasks of the workspace, run as `cargo xtask <task>` (an alias in
`.cargo/config.toml`): packaging Rune runtimes into toolchain archives and publishing the
signed index that `rune toolchain install` reads. The design is in
[`docs/design/toolchains.md`](https://github.com/runeengine/rune/blob/main/docs/design/toolchains.md#building).

The tasks use [`rune_toolchain`](https://github.com/runeengine/rune/tree/main/crates/rune_toolchain), the code a front installs with, so what
they publish is what a front reads; `tests/round_trip.rs` packages, publishes and installs.

## Releasing a version

CI does this ([`release.yml`](https://github.com/runeengine/rune/blob/main/.github/workflows/release.yml), see
[releasing](https://github.com/runeengine/rune/blob/main/docs/design/releasing.md)); by hand, it is:

```sh
# Once per target, after building (and OS code signing) rune-rt for it.
cargo xtask package-runtime --exe target/<target>/dist/rune-rt --target <target> --version <version> --out dist [--check]

# Once, with every target's archive and dist/*.tar.gz.json in dist/, in a checkout of the
# dist-index branch (site/), where the published index is.
RUNE_DIST_KEY_PASSWORD=... cargo xtask publish-index --fragments dist --current site --key index.key --official
```

- `package-runtime` writes `rune-runtime-<version>-<target>.tar.gz` and `<archive>.json`,
  the archive's entry for the index, as `--version`: the version of `runeengine_runtime`
  (`cargo pkgid -p runeengine_runtime`), which is the Rune version. `--check` runs the executable with `--toolchain-metadata`, only possible where it
  can run.
- `publish-index` reads the published index from a directory laid out as a server serves it
  (`--current <dir>`: `<dir>/runtime/index.json` and `.sig`, a checkout of `dist-index` or a
  mirror), checks it as a front does, against the keys a front trusts and the signing key,
  adds the version, and writes the signed index back (or to `--out`). `--new --out <dir>`
  starts an index for the first release. It needs no network: it uses `rune_toolchain`'s
  `index` feature. It also signs each archive with the same key, as `<archive>.minisig` next
  to it, for `rune toolchain install --from` without the index. `--with-archives` also
  copies the archives and their signatures to `<out>/runtime/<version>/`, as a mirror serves
  them.
- `--official`, on `publish-index` and `yank`, refuses a signing key that is not one of
  `OFFICIAL_KEYS`: fronts would refuse everything it signs. CI always passes it; mirrors with
  keys of their own do not.
- The archives and their signatures go to the GitHub release `v<version>`, which is
  published before the index is replaced.

## Other tasks

- `setup`: prepare a fresh clone, as
  [`CONTRIBUTING.md`](https://github.com/runeengine/rune/blob/main/CONTRIBUTING.md#setting-up-a-clone)
  says. Hooks the clone already has (`core.hooksPath`) are kept.
- `build-mod [<dir>...]`: build mods written in Rust into their mod directories, where `rmod.toml`
  is next to `Cargo.toml`. By default, all those in
  [`examples`](https://github.com/runeengine/rune/tree/main/examples). `setup` does it too.
- `html-engine [--release] <dir>`: build the engine that `rune run` shows web exports of other engines in,
  with `RUNE_HTML_ENGINE=<dir>`. On Linux only. It downloads CEF, which takes hundreds of MB, and
  keeps it in `CEF_PATH` if that is set.
- `install-tsc`: the part of `setup` that installs `tsc`, the compiler of TypeScript, in `.tools`.
- `yank --version <v> [--undo] --current <dir> --key <key> [--out <dir>]`: mark a published
  version yanked, or no longer.
- `keygen --out <dir> [--unencrypted]`: a new signing key, `index.key` (encrypted with
  `RUNE_DIST_KEY_PASSWORD`) and `index.pub`, the public key to add to `OFFICIAL_KEYS` or
  `RUNE_DIST_TRUSTED_KEYS`.
- `check-key --key <key>`: check that a signing key can be read, with
  `RUNE_DIST_KEY_PASSWORD`, and is one of `OFFICIAL_KEYS`. Run by hand in CI, on the key
  releases are signed with
  ([`check-key.yml`](https://github.com/runeengine/rune/blob/main/.github/workflows/check-key.yml)).
- `pre-commit`: check that the commit is not made on `main`, that the staged Rust files are
  formatted and that the staged files are in English, as `language` does. Run by the
  `pre-commit` hook in `.githooks`.
- `commit-msg <file>`: check a commit message by the rules of
  [`CONTRIBUTING.md`](https://github.com/runeengine/rune/blob/main/CONTRIBUTING.md#commit-messages),
  and its type against the staged files. Run by the `commit-msg` hook in `.githooks`.
- `pre-push`: check the names of the branches a push creates, by the rules of
  [`CONTRIBUTING.md`](https://github.com/runeengine/rune/blob/main/CONTRIBUTING.md#branches).
  Run by the `pre-push` hook in `.githooks`.
- `language`: check that comments and documentation are in English, by the rules of
  [`CONTRIBUTING.md`](https://github.com/runeengine/rune/blob/main/CONTRIBUTING.md#language),
  in every file git tracks. Run by
  [`ci.yml`](https://github.com/runeengine/rune/blob/main/.github/workflows/ci.yml).
- `check-versions`: check that every crate names its release in its `Cargo.toml`, and that the
  crates of a release have the same version, by the rules of
  [`toolchains.md`](https://github.com/runeengine/rune/blob/main/docs/design/toolchains.md#keeping-releases-in-lockstep).
  Run by [`ci.yml`](https://github.com/runeengine/rune/blob/main/.github/workflows/ci.yml).
- `pr-message --base <commit>`: check the title and description of a pull request, in
  `PR_TITLE` and `PR_BODY`, the same way, against what changes from `<commit>` to `HEAD`. Run
  by [`pull-request.yml`](https://github.com/runeengine/rune/blob/main/.github/workflows/pull-request.yml).

## For browsers

`cargo xtask-web`, another alias, turns on the feature `web` and builds, tests and measures the
[web prototype](https://github.com/runeengine/rune/blob/main/docs/design/web.md): `bundle`, `test`,
`bench`, `serve` and `types`. What only this depends on is not built for the tasks above.

## A local mirror

```sh
cargo xtask keygen --out keys --unencrypted
version=$(cargo pkgid -p runeengine_runtime | sed 's/.*[@#]//')
cargo xtask package-runtime --exe target/debug/rune-rt.exe --version "$version" --out dist --check
cargo xtask publish-index --fragments dist --new --key keys/index.key --out mirror --with-archives

RUNE_DIST_SERVER=file:///path/to/mirror RUNE_DIST_TRUSTED_KEYS=$(cat keys/index.pub) \
    rune toolchain install 0.0
```
