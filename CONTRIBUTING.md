# Contributing

## Setting up a clone

1. Install [rustup](https://rustup.rs/). It picks the Rust version of
   [`rust-toolchain.toml`](rust-toolchain.toml) by itself.
2. Install what Bevy and the linker need:
   - **Windows**: the "Desktop development with C++" workload of the Visual Studio Build Tools.
   - **macOS**: the Xcode command line tools, `xcode-select --install`.
   - **Linux**: `clang`, `mold` (at `/usr/bin/mold`) and Bevy's libraries. On Fedora, as in CI:

     ```sh
     sudo dnf install gcc gcc-c++ clang mold pkgconf-pkg-config \
         libX11-devel libxkbcommon-devel wayland-devel alsa-lib-devel systemd-devel
     ```

     For other distributions, see
     [Bevy's list](https://github.com/bevyengine/bevy/blob/main/docs/linux_dependencies.md).
3. Once per clone:

   ```sh
   cargo xtask setup
   ```

   It turns on the [Git hooks](#git-hooks) (`core.hooksPath`), adds
   `rustfmt`, `clippy` and the `wasm32-wasip2` target with rustup, and builds the mods
   in [`examples`](examples/README.md), whose `.wasm` is not committed: a test of
   the runtime loads one. Unless `PATH` has a `tsc` of version 7 or
   later, the compiler of TypeScript, it installs one in `.tools` of the clone, for the
   [web prototype](docs/design/web.md#building). It can be run again at any time.

Before opening a pull request, run what CI does:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo xtask language
cargo xtask check-versions
```

The Workers of the registry and of the accounts server are empty except as WebAssembly, so after a change to
them, or to what they use, lint them for it too. It takes the target `wasm32-unknown-unknown` and clang:

```sh
cargo clippy --locked --target wasm32-unknown-unknown -p runeengine_rmod_registry_worker -p runeengine_accounts_server_worker -p runeengine_worker_common -- -D warnings
```

## Language

Comments and documentation are in English. Text that has to be in another language, such as an
example of a translation, is marked with the reason, in a comment above it:

```md
<!-- allow-non-english: shows a translated title -->
```

It covers the lines up to the next blank one, and all of a code block that starts there. In
other files, write it as a comment of theirs: `// allow-non-english: ...`.

CI and a [Git hook](#git-hooks) refuse other scripts, such as Japanese or Cyrillic, without it.
In Rust files they only read comments; Clippy refuses strings with anything but ASCII. Write
those characters as escapes (`"\u{b7}"`), or, where that would be hard to read, put
`#[expect(clippy::non_ascii_literal, reason = "...")]` on the item. Names are ASCII only.
They cannot tell languages in the Latin script from English: reviewers look for those.

## The book

The guide for users, at <https://docs.runeengine.org>, is written in [`book/`](book) with
[mdBook](https://rust-lang.github.io/mdBook/). To preview it, install the version of mdBook in
[`install-mdbook.sh`](.github/scripts/install-mdbook.sh), then:

```sh
mdbook serve book --open
```

Pull requests that change it build it, and merging them
[publishes it](docs/design/releasing.md#the-book). Design notes go in `docs/design` instead.

## Simple over easy

When a problem has several solutions, and one is easy while another is simple, choose the simple
one:

- **Simple** is about the result: each part does one thing and can be understood without the
  others.
- **Easy** is about getting there: familiar, close at hand, or quick to write.

A simple solution may take more work now. The terms are those of Rich Hickey's talk
[Simple Made Easy](https://www.infoq.com/presentations/Simple-Made-Easy/).

## Specifications

[`docs/spec`](docs/spec) says what has to be followed to make or read a [mod](docs/spec/rmod.md) or an
[rpak](docs/spec/rpak.md), as it is implemented. A pull request that changes a format changes its
specification too. Why it is so, and what is only planned, goes in [`docs/design`](docs/design), which
links to the rules instead of repeating them, as do the READMEs of crates.

## Compatibility

Until the Rune runtime is 1.0.0, backward compatibility is not supported anywhere, and breaking
changes go on. This holds for all code, documentation and database schemas, whatever the version of
the crate they are in, the `rune` command and the registries included. It holds for mods too: the
interface they are built against can change, and mods made for an older runtime need not keep working.
Remove old forms instead of supporting them beside new ones, and do not write migrations. Breaking
changes are still [marked](#commit-messages) and written in changelogs.

Until the runtime is 0.1.0, do not write errors or warnings for data made before a breaking change
either. From 0.1.0 on, tell users of a change only if their data is of the minor version just before
it. See
[Until the runtime is 1.0.0](docs/design/toolchains.md#until-the-runtime-is-100).

## Branches

Changes reach `main` by pull request only, the maintainers' too: GitHub refuses a push to it.

Name a branch `<type>/<short-description>`: a type of [commit](#commit-messages), and a few
words in kebab-case, such as `feat/registry-web-pages` or `fix/missing-entry-component`. The
crate can be left out. The branch is deleted once merged.

- `release/*` is only for [release branches](docs/design/releasing.md#branches).
- Names that tools choose are fine as they are: Dependabot's, and `revert-<number>-<branch>`
  of GitHub's Revert button. A revert made by hand goes on `revert/<short-description>`.

A [Git hook](#git-hooks) checks the names of new branches when they are pushed. GitHub also
refuses those that do not start with a type and `/`, or are not among the names above, with
"Cannot create ref due to creations being restricted".

## Git hooks

Once [turned on](#setting-up-a-clone), these hooks check what you commit and push:

- `pre-commit`: the commit is not made on `main`, the staged Rust files are formatted, and
  what is staged is in [English](#language).
- `commit-msg`: the message follows the rules [below](#commit-messages).
- `pre-push`: the branches the push creates are [named](#branches) by the rules.

They run `cargo xtask`, so the first commit after a change to `xtask` waits for a build.
`--no-verify` skips them, on `git commit` and `git push`.

## Commit messages

Commits follow [Conventional Commits](https://www.conventionalcommits.org/), with the crate as
the scope:

```text
feat(rmod_registry): Add mod browsing pages, written with maud
fix(rune_runtime): Fail before starting when a mod's entry component is missing
ci: Leave slow Fedora mirrors early
```

- **Type**: what kind of change it is, for whoever uses the crate:
  - `feat`: something new
  - `fix`: a defect corrected
  - `perf`: faster or smaller, otherwise the same
  - `refactor`: code changed, behavior not
  - `test`: tests only
  - `docs`: documentation only, design notes included
  - `build`: manifests, dependencies, packaging and `xtask`
  - `ci`: workflows, their scripts, and Dependabot's settings
  - `chore`: anything else
- **Scope**: the crate's directory under `crates/` (`rmod`, `rune_cli`, ...), or `deps` for
  raised dependencies (`build(deps)`). When a commit changes several crates, name the one it
  is about, or two (`feat(rmod_api, rmod_client): ...`). Leave the scope out when the change
  belongs to no crate or to the whole workspace.
- **Breaking changes**: `!` before the colon (`feat(rmod_api)!: ...`), and a
  `BREAKING CHANGE:` footer saying what breaks and what to do about it.
- **After the colon**: the imperative, starting with a capital and without a final period. The
  whole subject stays within about 72 characters.
- **Body**: when the subject does not make it clear, why the change is made, wrapped at 72.
- **Reverts**: keep the subject git or GitHub writes, `Revert "feat(rmod): ..."`, or
  `Reapply "feat(rmod): ..."` for the revert of a revert: there is no `revert` type. Add to the
  body why it is reverted.

Types are there for reading the history. Versions and changelogs are still decided and written
by hand, not drawn from commits (see [Publishing](docs/design/toolchains.md#publishing) and
[Changelogs](docs/design/toolchains.md#changelogs)).

A [Git hook](#git-hooks) checks the format, that the scope exists, and that the type fits the
files changed. What it is sure of stops the commit; what it only suspects is a warning. It goes
by the endings of words and the paths of files, so it can be wrong: `git commit --no-verify`
skips it.

Pull requests are squashed into one commit, with their title as its subject and their
description as its body. CI checks both by the same rules, so a `BREAKING CHANGE:` footer goes
in the description. The commits inside a pull request can be named freely.
