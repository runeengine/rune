# rune_runtime (`runeengine_runtime`)

The Rune runtime as an executable, `rune-rt`: what a toolchain holds, one per installed
Rune version (see [`rune_toolchain`](https://github.com/runeengine/rune/tree/main/crates/rune_toolchain) and
[`docs/design/toolchains.md`](https://github.com/runeengine/rune/blob/main/docs/design/toolchains.md)).

It is a thin wrapper around the [`rune`](https://github.com/runeengine/rune/tree/main/crates/rune) library: it reads how the front started it
and runs the project. The library stays a library, so that the rpak app can embed it where
starting another executable is not possible (iOS, consoles).

## Starting it

It is not meant to be run by hand. The `rune` front starts it as the front to runtime
contract says (defined, for both sides, by `rune_toolchain::Launch`):

```text
rune-rt --contract 1 [--minimal] [--debug] [--mods <file>] -- <absolute project dir> [<project arg>...]
rune-rt --version
rune-rt --toolchain-metadata
```

`--version` and `--toolchain-metadata` are outside the contract and never change.
`--toolchain-metadata` prints the `toolchain.toml` describing this runtime, with its own file
name as the executable: the front reads it to link a local build, and packaging writes it
next to the executable.

| Exit code | Meaning |
|-----------|---------|
| 0         | The project ended normally |
| 1         | The project could not be run or failed; the reason is on stderr |
| 2         | The runtime does not understand how it was started, such as a contract version it does not speak |

## Building

```sh
cargo build --profile dist -p runeengine_runtime
```

To run projects with a local build, link it once and name it when running:

```sh
cargo build -p runeengine_runtime --features dev
rune toolchain link dev target/debug
rune +dev run path/to/project
```

It always enables the engine's `render` and `image_formats` features. Its `dev` feature,
Bevy's debugging aids, is off by default so that distributed runtimes never have it; turn it
on for local builds.

## Status

- Implemented: contract version 1, `--version`, `--toolchain-metadata`, linking it as a
  toolchain, packaging it as one (`cargo xtask package-runtime`), and the workflow that builds
  and publishes it (see
  [releasing](https://github.com/runeengine/rune/blob/main/docs/design/releasing.md)).
