# Releasing

Status: in use from 0.0.2, the first runtime released; 0.0.1 is on crates.io alone (see
[The first release](#the-first-release)). The workflows are
[`release.yml`](../../.github/workflows/release.yml),
[`crates.yml`](../../.github/workflows/crates.yml),
[`yank.yml`](../../.github/workflows/yank.yml),
[`check-key.yml`](../../.github/workflows/check-key.yml),
[`cli-tag.yml`](../../.github/workflows/cli-tag.yml),
[`cli-release.yml`](../../.github/workflows/cli-release.yml),
[`cli-check.yml`](../../.github/workflows/cli-check.yml) and
[`ci.yml`](../../.github/workflows/ci.yml); the repository settings they rely on (see
[Setting up the repository](#setting-up-the-repository)) are made, and each crate on crates.io
names its workflow. Both ways of publishing crates have been used: `release.yml` for the
runtime's, from 0.0.2, and `crates.yml` for the front and shared crates, from 0.1.1. `yank`
has not run yet, and neither has `cli-release`, which distributes the front from the first
version after 0.1.1. The runtime's call `cargo xtask package-runtime`,
`publish-index` and `yank`, with the official keys; see
[toolchains](toolchains.md#building) for what those do and why.

How a Rune release is built, signed and published by CI (GitHub Actions): a runtime archive
per target on a GitHub release, the runtime's crates on crates.io, and the signed index
that fronts read.

## What one release publishes

```text
GitHub Releases, tag v<version>             immutable once published
├── rune-runtime-<version>-<target>.tar.gz           × 4 targets
└── rune-runtime-<version>-<target>.tar.gz.minisig

crates.io                                  a version can be yanked, never replaced
└── runeengine_mod_host, bevy_rune, runeengine

dist-index branch, which https://dist.runeengine.org serves
└── runtime/index.json, runtime/index.json.sig       the version added, signed again
```

The front (`rune`) has a workflow and GitHub releases of its own (see [The
front](#the-front)).

## Branches

Development happens on `main`; the runtime is released from a branch per line of versions,
`release/v<major>.<minor>`. This is trunk-based development with release branches, with fixes
made upstream first (GitLab Flow's release branches are much the same):

```text
main ──●──────────●──────●──────────●──
       └ release/v0.0.2   └ release/v0.1
          ● v0.0.2           ● v0.1.0 ──● v0.1.1
```

- **Why not from `main`**: published games stay on the line they were made for, so older lines
  need fixes after `main` has moved on. With a branch from the start, a first release and a
  patch are made the same way, and changes to `main` do not hold back a release.
- **Before 0.1**, each 0.0.x is a line of its own, `release/v0.0.x`, with one release and no
  patches: whatever `main` holds next is 0.0.3, 0.0.4 and so on, breaking or not (see
  [Compatibility between releases](toolchains.md#compatibility-between-releases)). A defect of
  0.0.2 is fixed on `main` and released with the next one. What is said below of patches and
  maintained lines starts with 0.1.
- **Starting a line**: the branch is made from a commit of `main`, and `main` is then raised to
  the version of the next line (0.0.3 once `release/v0.0.2` exists, 0.2.0 once
  `release/v0.1` does), so that the two never hold the same version. The example project and
  its mod (`compat.rune`) keep asking for the newest version released, which people can
  install, and are raised once the next one is out.
- **Fixes** go into `main` first and are brought over with `git cherry-pick -x`, so that the next
  line never lacks one. Only what a patch release may contain is brought over (see
  [Compatibility between releases](toolchains.md#compatibility-between-releases)).
- **Fixes `main` does not need** are made on the release branch alone, once it is checked that
  `main` does not have the same defect in another form: code written anew may, and is then
  fixed in its own way. The commit's body says why `main` is left out, so that it is not taken
  for one forgotten. Maintained lines in between are checked too: a defect of 0.1 gone from
  `main` may still be in 0.2.
- **Patch versions** are raised on the release branch, not on `main`. Changelog entries made
  there are copied to `main`.
- **Which lines are maintained**: before 1.0, the newest; an older one only for a serious
  defect or a vulnerability. Branches are kept, so that any line can be patched later.
- **Workflows come from the branch they run on**: a change to `release.yml`, `ci.yml` or `xtask`
  that a maintained line needs is brought over like a fix. `publish-index` refuses an index of
  another format, so a line older than a format change needs the new `xtask` before it can
  release. `yank` runs from `main` for every line.
- **Not covered by the schedules**: the daily advisory check and Dependabot look at `main`
  alone.
- **Other releases**: the front, if it ever needs lines of its own, takes `release/cli-v0.1`, like
  its [tag](toolchains.md#tags).

## Starting a release

A release is started by hand, with `workflow_dispatch` on its [release branch](#branches)
("Run workflow"), not by pushing a tag. Its one input, `mode`, is `release`, `bootstrap` (see
[The first release](#the-first-release)) or `dry-run` (see [Dry runs](#dry-runs)), the
default, so that a run started by mistake publishes nothing.

- The version is the runtime release's, read from `runeengine_runtime`
  (`cargo pkgid -p runeengine_runtime`), bumped in a commit beforehand with the
  other crates of that release (see [Crate versions](toolchains.md#crate-versions)). The
  workflow takes no version input, so the version released and the version built can never
  differ; it passes the version it read to `package-runtime`.
- The tag `v<version>` is [signed and pushed](#signing-the-tag) by the job `release`, once every
  build has passed and a maintainer has approved it. A failed build therefore leaves no tag behind,
  which matters because no tag can be moved or deleted.
- It refuses to start when the tag already exists, or the published index already lists the
  version (`publish-index` refuses that too, but only at the end, after every build).
- A tag `v<version>` made too early, before the run has started, makes `check` refuse that
  version. Once made, no tag can be moved or deleted (see
  [Setting up the repository](#setting-up-the-repository)).

A tag-push trigger is the usual alternative. It was not chosen because a pushed tag exists
before anything is built, and a failed or wrong build leaves a tag to be deleted and pushed
again.

### Signing the tag

A release's tag is annotated and signed in CI, with a GPG key used for nothing else. The job that
holds the key waits for the approval of the environment `release`, and then:

1. [`sign-release-tag.sh`](../../.github/scripts/sign-release-tag.sh) signs the tag on the
   commit that was built, checks it, since it could not be taken back, and pushes it. A tag that
   exists already, when the job is run again, is left as it is.
2. [`check-release-tag.sh`](../../.github/scripts/check-release-tag.sh) reads the tag back from
   GitHub, and fails unless it is on that commit and signed by the key whose fingerprint
   [`release-tag-signer.sh`](../../.github/scripts/release-tag-signer.sh) holds.

- **Why signed in CI**: signed by hand, as up to `cli/v0.1.3`, every release stopped for commands
  and a passphrase on the maintainer's machine.
- **What it costs**: the signature now says that the release was approved in `release`, no longer
  that the maintainer's machine was there too. Someone who took over the maintainer's GitHub
  account could approve, and so sign. The environment's reviewer is what protects tags.
- **A key of its own**, not the maintainer's personal one, nor a subkey of it: if it leaks, it is
  removed from the account and replaced, and nothing else was signed with it. While it is on the
  account, whoever holds it can sign commits that GitHub shows as verified by the maintainer.
- **No passphrase**: it would be stored beside the key, for the same jobs to read.

To make the key, or replace it, on the maintainer's machine:

1. Make it, in a directory of its own. The email is one that is verified on the GitHub account,
   or its `users.noreply.github.com` address; GitHub shows tags as verified only then.

   ```sh
   export GNUPGHOME=$(mktemp -d)
   gpg --batch --passphrase '' --quick-generate-key "<name> <<email>>" ed25519 sign never
   gpg --list-keys --with-colons | awk -F: '$1 == "fpr" { print $10 }'
   gpg --armor --export
   ```

2. Add the public key, the last command's output, to the account (Settings, SSH and GPG keys).
   Keys that signed earlier tags stay there, unless they leaked, so that those stay verified.
3. Set the private key as the secret `RUNE_TAG_KEY` of the environment `release`, then delete the
   directory. There is no backup: a key that is lost is replaced.

   ```sh
   gpg --batch --export-secret-keys | base64 | tr -d '\n' |
     gh secret set RUNE_TAG_KEY --env release --repo runeengine/rune
   gpgconf --kill all && rm -rf "$GNUPGHOME" && unset GNUPGHOME
   ```

4. Put the fingerprint, printed in the first step, in `release-tag-signer.sh`: on `main`, and
   brought over to maintained lines like a fix.
5. Run [`check-key`](#checking-the-key).

## Jobs

```text
check ──► build (matrix, 4 targets, no secrets) ──► release (environment `release`)
      ──► crates (environment `crates`) ──► index
```

### check

- Reads the version from `Cargo.toml`; fails if `v<version>` exists, the index on
  `dist-index` lists it, or crates.io has it for `runeengine_mod_host`, `bevy_rune` or `runeengine`.
- Fails unless the branch is the one of the version's line (`release/v0.1` for 0.1.2,
  `release/v0.0.2` for 0.0.2) and the commit is its tip (a dispatch from another branch is a
  dry run, see [Dry runs](#dry-runs)).
- Fails unless [CI](#ci) passed on the commit, on its push to that branch. It runs no tests
  itself: it only reads CI's result (`gh run list`), so a release never waits on tests that
  already ran, and a commit CI failed on, or has not finished, is never released. A dry run
  skips this.

### CI

[`ci.yml`](../../.github/workflows/ci.yml) runs on every pull request and every push to
`main` or a [release branch](#branches):

- **Lint**: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked` with
  warnings denied, `cargo xtask language`: comments and documentation are in
  [English](../../CONTRIBUTING.md#language), and `cargo xtask check-versions`: the crates of
  a release [share a version](toolchains.md#keeping-releases-in-lockstep). Once, on Linux.
- **Check dependencies**: `cargo deny check bans licenses sources` against
  [`deny.toml`](../../deny.toml): only permissive licenses, apart from the exceptions it
  names; only crates.io; duplicated versions reported, not refused. cargo-deny is installed
  from its release, checked against a hash kept in
  [`install-cargo-deny.sh`](../../.github/scripts/install-cargo-deny.sh).
- **Package**: every crate that is published on crates.io is packaged and built from its
  package; see [Checking crates](#checking-crates).
- **Lint workflows**: actionlint (syntax, expressions, and the shell in `run:` through
  shellcheck) and zizmor (permissions, template injection, credentials left on disk,
  unpinned actions) over `.github`. `release.yml` holds the signing key and runs rarely, so
  its mistakes would otherwise first show up on a release. actionlint does not know the
  `xcode-27` label yet: `.github/actionlint.yaml` declares it.
- **Test**: `cargo test --workspace --locked`, after building the wasm mod the runtime's
  minimal-mode test loads (components are not committed). On Linux (in the same `fedora:44`
  container as release builds) and Windows x64, and for release branches (pushes to them and
  pull requests into them) also on Linux Arm and Windows Arm; not on macOS [for
  now](#macos-is-paused). `main` and other pull requests skip the Arm runners, which are
  slower and scarcer: an Arm-only failure shows up once the change reaches a release branch.
  A release of the runtime needs CI to have passed on the push to its release branch, so
  every target is tested before it is released. The front is released from `main`, so its Arm
  executables are built, but not tested.

**Changes to documentation alone** skip Test and Package, which take the longest. The job
`changes` finds them with [`docs-only.sh`](../../.github/scripts/docs-only.sh): Markdown in
`docs/`, `changelogs/` and the root, and anything in `book/`. What is under `crates/` and
`examples/` never counts, READMEs included, since they are packaged.

- **Everything runs when in doubt**: when the job fails, or has nothing to compare with.
- **On `main`, compared with the last commit CI passed on**, not with the one before, whose run
  may have failed or been cancelled: CI passing on a commit still means that its code was tested.
- **Never on a push to a release branch**: every target is tested on the commit released.
- **Not by `paths-ignore`, nor in a matrix**: `main` [requires](#setting-up-the-repository) these
  checks by name. A skipped job counts as passed, but a workflow that does not run, or a skipped
  matrix, never reports the names. So each is a job of its own, the Arm ones too.

**A newer commit cancels the run of the one before** on `main`, as on a pull request. CI has then
not passed on the older commit, so nothing can be released from it: not a front or shared crate,
nor the front. Release from a newer commit that CI passed on. A release branch may still start
on it, since each commit there has a run of its own, which is never cancelled.

Unlike release builds, it uses a cache (`Swatinem/rust-cache`): what it builds is never
published. GitHub keeps 10 GB of caches for the repository and drops those used longest ago
beyond that, and a pull request's cache is of no use to others, so only `main` saves them,
and the rest restores what it saved. One set of them, with those of
[`web.yml`](../../.github/workflows/web.yml), is about 7 GB, and every change to the dependencies
saves another. So once the jobs on `main` are done, the job `prune-caches` of both workflows
deletes the ones that a newer one replaced
([`prune-caches.sh`](../../.github/scripts/prune-caches.sh)). The Arm jobs use none, and debug
information is left out (`CARGO_PROFILE_DEV_DEBUG=0`) to keep them small. Each job has a time
limit (30 minutes for lint, 60 for a test job, where a cold Windows build takes about 25), so a
hung test fails the run instead of holding a runner for GitHub's default of six hours.

Security advisories are checked apart, by
[`advisories.yml`](../../.github/workflows/advisories.yml) (`cargo deny check advisories`):
daily, and on pull requests and pushes that change `Cargo.lock` or `deny.toml`. An advisory
is published whatever this repository does, so in `ci.yml` a new one would fail every pull
request, whatever it changes; a failing daily run is fixed on `main` instead. An advisory
that cannot be fixed yet, such as one deep in a dependency that pins the affected version,
is ignored in `deny.toml` with the reason it does not apply, and dropped once it can be.
It does not hold back a release.

Dependabot ([`dependabot.yml`](../../.github/dependabot.yml)) opens weekly pull requests for
the actions, which are pinned by commit SHA and would otherwise never move, and for the Cargo
dependencies, the test mod's lockfile included; CI tests them like any other. It takes a
release only once it has been out for a week, so that a compromised one is more likely to
have been pulled first. Dependabot does not update the actionlint image (named by digest in
`ci.yml`), the zizmor version given to its action, or cargo-deny: those are raised by hand.
Nor does it raise oxc, which is kept at the version jco uses, and raised with it.

### Dependabot

[`dependabot-review.yml`](../../.github/workflows/dependabot-review.yml) has Claude review each
of Dependabot's pull requests to `main`: what changed between the versions, and whether it
reaches what this repository uses. The review is posted as a comment. What happens next depends
on the versions, compared by
[`classify-dependabot.sh`](../../.github/scripts/classify-dependabot.sh):

- **Compatible updates**, by Cargo's rule (1.2 to 1.3, 0.2.3 to 0.2.4), actions included, are
  merged once Claude approves and the required checks pass. If either does not, the pull request
  waits for a person.
- **Breaking updates** (1.x to 2.x, but also 0.2 to 0.3) always wait for a person, whatever Claude
  says. So does a group with a single one, or an update whose versions cannot be read.
  Dependabot's own `update-type` is not used, since it calls 0.2 to 0.3 minor.
- **Pull requests someone else pushed to** are neither reviewed nor merged.
- **Pull requests closed without merging** have their branch deleted. Dependabot does so itself
  for a single dependency, but not for a group. "Restore branch" on the pull request brings it
  back.

What keeps this safe:

- It runs on `pull_request_target`, so from the workflow of `main`: a pull request that raises
  the actions it uses does not run them with its secrets. It never checks out the pull request.
- Release notes are written by others and may try to instruct Claude. Claude has no shell, writes
  nothing, and fetches only from a few sites; its job's token can only read. It returns a verdict,
  and another job merges.
- The merge names the reviewed commit, so one pushed since is refused. GitHub's auto-merge is not
  used, since it could stay on after a new push. The ruleset of `main` applies as to anyone.
- The merge is made by a GitHub App: one made with the workflow's own token would start neither
  CI nor the book on `main`.

When Claude cannot be reached, the job fails and nothing is merged: run it again, or merge by
hand, since none of these jobs is a required check. After a change to the workflow,
`@dependabot rebase` on a pull request tries it.

### macOS is paused

GitHub does not reliably assign the `xcode-27` runner: a job that gets none is cancelled after
15 minutes, which fails CI or the release it belongs to. So until it does, nothing runs on
macOS: no tests, and no builds of the runtime or the front. That is acceptable while Rune is at
0.0.x.

- **What macOS users get**: `rune toolchain install` picks the newest version with an archive for
  their machine, so runtime 0.0.2 stays installable. `install.sh` gives the newest front, and
  fails on macOS once that one has no archive for it: the README and the book say to build the
  front from source there. A failure of the tests only on macOS goes unnoticed.
- **To resume**: uncomment the macOS entries in `ci.yml`, `release.yml` and
  `dist-workspace.toml` (then run `dist generate`), and undo what the README, the book,
  [Supported platforms](toolchains.md#supported-platforms) and this document say of it. Versions
  released in between stay without macOS: a published version is never added to.

### Checking crates

`ci.yml` runs `cargo publish --dry-run`, which does all that publishing does up to the upload:
it packages each crate and builds it from its package.

- **Not `cargo package --workspace`**: it takes the crates with `publish = false` too, and stops
  at the first one another names without a version. `cargo publish --workspace` leaves them
  out.
- **Two jobs**: the runtime's crates, which build Bevy, and every other one. Packaged without
  the others, the runtime's are known not to depend on a crate another release publishes. A
  new crate falls in the second job without being named.
- **A change without a new version**: the crates are built against each other as they are in
  the workspace, so a crate that uses a change to another passes here even when crates.io has
  that other one's version without the change. So
  [`check-published.sh`](../../.github/scripts/check-published.sh) compares each package with
  crates.io's for the same version. On a pull request it only warns, since versions are raised
  when a release is made, and one raised dependency can change many crates. `crates.yml` runs
  it with `--deny`, on the crate and the workspace crates it depends on; the runtime's crates
  depend on none of another release.

### build

One job per target, each on a native runner, so that nothing is cross-compiled and
`package-runtime --check` (which starts the runtime) runs everywhere:

| Target | Runner | Notes |
|---|---|---|
| `x86_64-pc-windows-msvc` | `windows-2025` | |
| `aarch64-pc-windows-msvc` | `windows-11-arm` | |
| `aarch64-apple-darwin` | `xcode-27` (macOS 27, with Xcode 27 and its SDK) | [Paused](#macos-is-paused). `MACOSX_DEPLOYMENT_TARGET=27.0` |
| `x86_64-unknown-linux-gnu` | `ubuntu-24.04`, in a `fedora:44` container | glibc 2.43 comes from the container, not the runner |
| `aarch64-unknown-linux-gnu` | `ubuntu-24.04-arm`, in a `fedora:44` container | same |

Linux builds move to Ubuntu 26.04 runners, without a container, once GitHub offers them:
Ubuntu 26.04 has glibc 2.43 too, and a plain runner is simpler than a container on one.

Each job:

1. Checks out the commit `check` approved (by SHA, not by branch name, so a push in between
   changes nothing).
2. Installs the pinned Rust version (see [Reproducing a build](#reproducing-a-build)), and
   on Linux the system libraries Bevy needs, plus `clang` and `mold`, which
   `.cargo/config.toml` uses as the linker for both Linux targets. The package list
   in the workflow is the documented list. `dnf` is told to leave slow mirrors early, which
   it hardly does by default.
3. `cargo build -p runeengine_runtime --profile dist --locked --target <target>`, without
   features, so the runtime has no `dev`.
4. OS code signing, when it exists (see [Code signing](#code-signing)). It comes before
   packaging, because signing changes the executable and the index lists the archive's hash.
5. `cargo xtask package-runtime --exe ... --target <target> --out dist --check`.
6. Uploads `dist/` (the archive and its `<archive>.json` fragment) as a workflow artifact.

Build jobs get no secrets and only `contents: read`. They use no cache: a release is built
from nothing, so that a cache poisoned by another workflow cannot reach a published runtime.
A release takes longer, which is fine for something done a few times a month.

### release

Runs in the protected environment `release`, the only place the signing keys exist:

- **Environment**: deployment only from release branches (and `main`, for `yank`, `check-key` and `cli-tag`), and a
  required reviewer approves each run, after the builds have succeeded and before anything is
  signed. While the project has one maintainer, they approve their own runs: the approval is
  a last look before signing, not a second person.
- **Secrets**: `RUNE_TAG_KEY`, the [key for tags](#signing-the-tag); `RUNE_DIST_KEY`, the encrypted `index.key` (base64), and
  `RUNE_DIST_KEY_PASSWORD`. The key is written to a temporary file for the signing step and
  removed after it. The backup key is never here (see
  [Signing](toolchains.md#signing)).
- **Permissions**: `contents: write` (the tag and the release), plus `id-token: write` and
  `attestations: write` for build provenance.

Steps:

1. [Signs and pushes the tag](#signing-the-tag), before anything is built, since that runs the
   build scripts of dependencies; then downloads every build's `dist/`, and
   checks out `dist-index` into `site/`.
2. `cargo xtask publish-index --fragments dist --current site --key <key> --official`: refuses
   a key that is not one of those built into fronts, checks the published index as a front
   does, adds the version, signs the index, and signs each archive (`<archive>.minisig`). If
   the key is refused, nothing is public yet: correct the environment's secrets, and use
   "Re-run failed jobs".
3. Attests build provenance for each archive (`actions/attest-build-provenance`). Fronts do
   not check it; it lets anyone tie an archive to this workflow run and commit.
4. Creates the release `v<version>` as a draft, on the signed tag, uploads every archive
   and `.minisig`, and only then publishes it. With immutable releases on, publishing locks
   the assets and the tag.
5. Hands the signed index to [`index`](#index) as an artifact, with its SHA-256 and the index
   it was made from as outputs of the job.

### crates

Publishes `runeengine_mod_host`, `bevy_rune`, then `runeengine`, on crates.io: after the release, so that nothing
reaches crates.io from a run that could not publish its executables.

- **A job of its own**: `cargo publish` builds each crate, which runs the build scripts of
  every dependency; they must not run where the signing key is, nor with a token that can
  write to the repository. The job has `id-token: write` and `contents: read` alone.
- **An environment of its own**, `crates`, with the same branches and reviewer as `release` but
  no secrets. A release is therefore approved twice, the second time for crates.io.
- **In dependency order**, one crate at a time, so that a run that stops leaves only crates
  whose dependencies are already there. Each gets a token of its own from crates.io, which
  lasts 30 minutes, since each builds Bevy.
- **In the `fedora:44` container** of the Linux builds, which has the libraries Bevy needs.

### index

Last, so that the index never lists something that cannot be downloaded, and that fronts see a
version only once all of it is out. Commits `runtime/index.json` and `.sig` to `dist-index` and
pushes. [The domain](#the-domain) serves what the branch holds, some minutes later at most.

- **No environment**: it has no key, and what it pushes was signed, so approved, in `release`.
  It has `contents: write`, and runs nothing but `git`.
- **It checks what it pushes**: that the artifact is what `release` signed (its SHA-256), since
  build scripts run in other jobs of the run; and that the index on `dist-index` is still the
  one it was made from. Another release or a yank may run between a failed attempt and the
  next, and the index signed before would undo it.

The whole workflow runs in one `concurrency` group that never cancels, so two releases
(or a release and a yank) never race on `dist-index`.

### When publishing fails part way

- Before step 4 of `release` nothing but the tag is public: use "Re-run failed jobs". A new run
  is refused, since the tag exists. If only a new commit can fix the failure, the version is
  given up and the next one released.
- After the release is published but before the index is pushed, the release exists and
  the index does not list it. Fronts see nothing; `rune toolchain install --from` already
  works. "Re-run failed jobs" goes on from the job that failed. When that is `release`, it
  skips creating the release and checks that the published archives are the ones it would
  upload (same SHA-256). A draft left by a failed run is deleted and made again.
- When `index` finds that the index on `dist-index` has changed since, re-run the job `release`
  alone: it signs the index as it is now, and GitHub runs the jobs after it again.
- Only "Re-run failed jobs" does this: it reuses the builds' artifacts. "Re-run all jobs"
  would build again, and executables are not reproducible, so the archives would no longer
  match a published release; `check` refuses it anyway once the tag exists.
- A version that was published with a defect is never replaced: it is yanked and fixed in a
  new patch release (see [Keeping versions](toolchains.md#keeping-versions)).

### Publishing crates, and running it again

The job [`crates`](#crates) decides crate by crate, with
[`publish-needed.sh`](../../.github/scripts/publish-needed.sh):

- **A version cannot be published twice**, so running the job again skips each crate whose
  version crates.io already has, and goes on with the rest. It does not skip blindly: it
  packages the crate (`cargo package`) and compares its checksum with the one crates.io
  lists for that version. A crate that differs fails the run, since the version on
  crates.io can no longer be the commit being released; that release is then fixed by a new
  patch version, as for a defect. `cargo package` gives the same bytes when run twice on one
  machine and commit; it was not compared between systems, so the job that runs again must be
  on the same one.
- **`check` refuses** a version that crates.io already has for any of the release's crates,
  as it refuses one already in the index: crates published by a failed run are reached only
  through "Re-run failed jobs", on the same commit.
- **A crate crates.io does not have at all** is passed over with a warning, since trusted
  publishing cannot make one: its first version is [published by
  hand](#publishing-crates-for-the-first-time) once the run is done. Failing would hold back
  the index of the release its crates wait for.
- **Rate limits**: crates.io takes 30 new versions at once, then one a minute. A run that stops
  on it is run again once the limit allows, the same way.

### Publishing the front and shared crates

They are published by a workflow of their own,
[`crates.yml`](../../.github/workflows/crates.yml). The front's executables are released
after its crate, by [another](#the-front).

- **Started by hand** on `main` with the name of one crate, in the environment `crates`. It takes
  no version: it publishes the one in the manifest, as the runtime's does.
- **Checks first**, in a job that asks for no approval and gets no token, that CI passed on
  the commit, and ([`check-crate.sh`](../../.github/scripts/check-crate.sh)) that:
  - the crate is one this workflow publishes, by the release its manifest names
    ([`package.metadata.rune`](toolchains.md#keeping-releases-in-lockstep)), and its version
    is not on crates.io yet;
  - every workspace crate it depends on, directly or not, is on crates.io in the version it
    has on `main`, and did not [change without a new one](#checking-crates). Those that are
    not are published before it, one run each.
- **Builds against crates.io**: `cargo publish` of one crate alone takes the others from there,
  so the package that is uploaded is known to build with what is there. It is never run with
  `--no-verify`.

## Yanking

A second workflow, `yank`, started by hand with a version and `undo`, in the same
environment and concurrency group: checks out `dist-index`, runs `cargo xtask yank`, and
pushes the index signed again. The release itself is untouched.

Once the runtime's crates are on crates.io, that version of each of them is yanked (or
unyanked) there too, by hand right after the run: `cargo yank runeengine@<version>`, then
`bevy_rune` and `runeengine_mod_host`, with a token of the `yank` scope that is revoked afterwards. crates.io takes a
token from trusted publishing to publish only, and one kept in GitHub for something done so
rarely is not worth its risk. The run's summary gives the commands, so that a version is
not left yanked in one place and offered in the other. To unyank, the order is the
reverse, so that none is ever offered with a dependency that is yanked.

## The first release

The first runtime released is 0.0.2. In the mode `release`, the workflow never starts an index
(`publish-index --new`): if checking out `dist-index` ever failed silently, `--new` would publish
an index without every earlier version. The first index is made once, by the mode `bootstrap`,
which fails when `runtime/index.json` already exists on `dist-index`, and is otherwise the same
workflow.

0.0.1 has no tag, release or runtime: only `bevy_rune` and `runeengine` were published on
crates.io in that version, by hand, so that trusted publishing could be set up for them (see
[Publishing crates for the first time](#publishing-crates-for-the-first-time)). GitHub does not
accept the tag `v0.0.1` in this repository: it belonged to an immutable release of an earlier
one of the same name.

## Publishing crates for the first time

Trusted publishing is set up on crates.io for a crate that exists, so the first version of
each crate is published once, by hand, with an ordinary API token; every later version is
published from CI (see [Publishing](toolchains.md#publishing)).

Done for every crate published so far: the front and shared crates with 0.1.0, and the
runtime's with 0.0.1. The steps, for a new crate:

1. **Ready**: a clean checkout of a commit CI passed on, of `main` for a front or shared crate
   and of the release branch for one of the runtime's, whose release must be out: its workflow
   [passes over](#publishing-crates-and-running-it-again) a crate that does not exist yet. The front has the address of the index
   built in, so that address must be the final one, and served.

   A new crate that one of the runtime's already on crates.io depends on, such as
   `runeengine_mod_host`, has to be there before that release instead: the job
   [`crates`](#crates) could not publish the one that depends on it. Since the workflow refuses a
   version that is already published, publish a pre-release by hand (`0.0.3-alpha.1` for 0.0.3).

   `runeengine_mod` has to be there before the next release of the front: the mods that `scribe new` starts depend on
   it, and do not build without it. Nor do they run before the next release of the runtime, the first with `rmod:api`.
2. **Token**: signed in to crates.io as the maintainer, create an API token with the
   `publish-new` scope alone, limited to the crate names `runeengine*` and `bevy_rune`, that
   expires the next day. It is never stored: not in GitHub, and not with `cargo login`, which
   writes it to a file.
3. **Publish**, with the token in `CARGO_REGISTRY_TOKEN`, in dependency order when there are
   several:

   ```sh
   cargo publish --locked -p <crate>
   ```

   crates.io takes five new crates at once, then one every ten minutes.
4. **Revoke** the token on crates.io as soon as every crate is there, without waiting for it
   to expire.
5. **Owners**: `cargo owner --add github:runeengine:<team>` for each crate, so that the
   crates do not depend on one account (see [Before publishing](toolchains.md#before-publishing)).
   It needs a token with the `change-owners` scope, or crates.io's own pages.
6. **Trusted publishing**, in each crate's settings: GitHub, owner `runeengine`, repository
   `rune`, the workflow that publishes that crate (`release.yml` for `runeengine_mod_host`, `bevy_rune` and
   `runeengine`, `crates.yml` for the others), and environment `crates`. Then turn on the setting that refuses API tokens
   for new versions, so that a leaked one can publish nothing.

## Dry runs

The workflow can be dispatched from any branch with `dry-run`, to test the workflow
itself: it builds and packages every target as a release does, and runs `publish-index`
with a throwaway key made in the run (`keygen --unencrypted`) and `--new --with-archives`
into a directory uploaded as an artifact: a mirror that can be tried with
`RUNE_DIST_SERVER=file://...` and `RUNE_DIST_TRUSTED_KEYS` (its public key is `index.pub`
in it). The run itself installs the Linux x64 runtime from that mirror with the front
(`rune toolchain install`), as a user would. It does not use the `release` environment, so
it never sees the real key, and creates no tag, release or commit.

## Checking the key

A dry run never sees the real key, so it cannot tell whether the environment holds the right
one, and a release only finds out once every target is built. The workflow `check-key`,
started by hand on `main` and approved like a release, reads the key and its password in the
`release` environment and checks that the key is one of those built into fronts
(`cargo xtask check-key`). It also signs a tag that it never pushes with the [key for
tags](#signing-the-tag), and checks it as a release does. It has no permission to write, and
prints only the public key. It is run before the first release, and whenever the secrets change.

## Setting up the repository

The workflows rely on settings made by hand, once:

- **Environment `release`**: deployment branches `release/v*`, and `main` for `yank`, `check-key` and `cli-tag`; the
  maintainer as required reviewer, with "Prevent self-review" off so that they can approve
  their own runs; secrets `RUNE_DIST_KEY` (the primary's encrypted `index.key`, base64:
  `base64 -w0 index.key`), `RUNE_DIST_KEY_PASSWORD`, and `RUNE_TAG_KEY` (see [Signing the
  tag](#signing-the-tag)), tried with
  [`check-key`](#checking-the-key) once set. No other environment or repository
  secret holds them.
- **Environment `crates`**: deployment branches `release/v*`, and `main` for `crates.yml`; the
  same reviewer as `release`, with "Prevent self-review" off; no secrets. Made before the
  first run that publishes crates, since GitHub creates a missing environment without
  restrictions. Each crate on crates.io names it, with its workflow, as its [trusted
  publisher](#publishing-crates-for-the-first-time).
- **Immutable releases** on, so that published archives and tags cannot be replaced.
- **Tag ruleset** on every tag, whatever its prefix (see [Tags](toolchains.md#tags)):
  updating and deleting restricted, with an empty bypass list. Creating is not restricted
  (see [Starting a release](#starting-a-release)). Removing a tag made by mistake takes
  disabling the ruleset for a moment.
- **Branch ruleset** on `main`: deleting and force pushes blocked, with an empty bypass list,
  since release branches start on its commits and `cherry-pick -x` names them.
- **Branch rulesets** on `release/*`, two of them, since a bypass covers a whole ruleset: one
  blocks deleting and force pushes, with an empty bypass list; the other restricts creating,
  with repository administrators on its bypass list, since a branch of that name may ask for
  the signing key.
- **Branch ruleset** on `main` and `release/*`: changes come through a pull request, with an
  empty bypass list, so for administrators too. It asks for no approval, since a lone
  maintainer cannot approve their own pull request: once there are two, it is to ask for one
  from the owner of the files changed ([`CODEOWNERS`](../../.github/CODEOWNERS)), again
  after a new push. It also requires the checks of
  [`ci.yml`](../../.github/workflows/ci.yml) and
  [`pull-request.yml`](../../.github/workflows/pull-request.yml) to pass, by the names of
  their jobs: renaming one means changing the ruleset too. `Test (macOS)` is not required,
  and [does not run for now](#macos-is-paused).
- **Branch ruleset** on every branch but the names
  [`CONTRIBUTING.md`](../../CONTRIBUTING.md#branches) allows: creating blocked, with an empty
  bypass list. Matching names by regular expression takes GitHub Enterprise, so the allowed
  ones are listed as exclusions: `<type>/*` for each type, `revert/*`, `revert-*/**/*`,
  `dependabot/**/*`, `main`, `release/*`, and `dist-index`. A new type, or a tool
  that makes branches, has to be added there. The rest of a name is checked by the `pre-push` hook
  alone.
- **Pull requests** created by collaborators only (Settings, General, Features): people with
  write access. To be opened to everyone once outside contributions are wanted.
- **Merging** by squash only: a pull request becomes one commit on its branch, which a fix can
  be cherry-picked from whole. The default message is the pull request's title and
  description, which follow [`CONTRIBUTING.md`](../../CONTRIBUTING.md#commit-messages) too:
  [`pull-request.yml`](../../.github/workflows/pull-request.yml) checks them.
- **Head branches** deleted automatically once merged, so that Dependabot's do not pile up.
  The rulesets above keep `main` and `release/*` from being deleted this way.
- **Secret scanning** and its **push protection** on, so that a token committed by mistake is
  stopped at the push, or reported.
- **Wiki and Projects** off, being unused: documentation lives in the repository, where it
  changes in the same pull request as the code.
- **Pages**: source GitHub Actions, with the domain `docs.runeengine.org`, a `CNAME` record to
  `runeengine.github.io`, and HTTPS enforced. The domain is set here and not in a file: with this
  source, GitHub ignores `CNAME` files.
- **Environment `github-pages`**: deployment branch `main` only, no secrets. Used by
  [`book.yml`](../../.github/workflows/book.yml).
- **DNS** (Cloudflare): `dist` as described in [The domain](#the-domain). The `TXT` record
  `_github-pages-challenge-runeengine` stays, since it proves to GitHub that the organization
  owns `runeengine.org`.
- **Actions**: workflow permissions read-only by default (the workflows ask for more per
  job).

- **Environment `cloudflare`**: deployment tags `cli/v*` only; secret `CLOUDFLARE_API_TOKEN`, a
  Cloudflare API token with the permission Zone, Single Redirect, Edit on the zone `runeengine.org`
  and nothing else. Made before the first release that uses
  [`cli-redirects.yml`](../../.github/workflows/cli-redirects.yml), since GitHub creates a missing
  environment without restrictions. Whoever can push such a tag can use the token, since creating
  tags is not restricted: with a second maintainer, add a required reviewer.
- **Environment `dependabot`**: deployment branch `main` only, and no required reviewer, since it
  is to run unattended; used by
  [`dependabot-review.yml`](../../.github/workflows/dependabot-review.yml). Made before that
  workflow reaches `main`, since GitHub creates a missing environment without restrictions. It
  holds:
  - secret `CLAUDE_CODE_OAUTH_TOKEN` (from `claude setup-token`, for a Claude subscription) or
    `ANTHROPIC_API_KEY`: one of the two;
  - variable `MERGE_APP_CLIENT_ID` and secret `MERGE_APP_PRIVATE_KEY`, of a GitHub App owned by
    the organization, installed on this repository alone, with the repository permissions
    Contents, Pull requests and Workflows, all read and write (Workflows for raised actions), and
    no webhook.
- **Actions policy** `dependabot-review: pull_request_target` (Settings, Actions, Policies): allows
  that event for `.github/workflows/dependabot-review.yml` alone. GitHub blocks it by default in
  public repositories, and the workflow then fails to start.

## The domain

Fronts ask `https://dist.runeengine.org` for everything (see [Locations are not trusted, hashes
are](toolchains.md#locations-are-not-trusted-hashes-are)). It holds no files. A Worker of Cloudflare's
gives [the index](#serving-the-index); everything else is a redirect, set by four Redirect Rules (302,
without the query string):

| Request URL (wildcard pattern) | Target URL |
|---|---|
| `http*://dist.runeengine.org/runtime/*/*` | `https://github.com/runeengine/rune/releases/download/v${2}/${3}` |
| `https://dist.runeengine.org/install.sh` | `https://github.com/runeengine/rune/releases/download/cli/v<version>/runeengine_cli-installer.sh` |
| `https://dist.runeengine.org/install.ps1` | `https://github.com/runeengine/rune/releases/download/cli/v<version>/runeengine_cli-installer.ps1` |
| `https://dist.runeengine.org/schemas/rmod.schema.json` | `https://raw.githubusercontent.com/runeengine/rune/main/crates/rmod_manifest/rmod.schema.json` |

- **DNS**: `dist` is an `AAAA` record to `100::`, an address that discards what it is sent, and
  is proxied, so that Cloudflare answers for it. Nothing ever connects to the address.
- **302, not 301**: a permanent redirect may be remembered, and would hold back a move.
- **Nothing to do in a runtime's release**: the rule holds for every version, and for `.minisig`
  files, and the Worker reads the branch. The release is published before the index lists
  it, so a redirect never leads to an archive that is not there yet.
- **The installers' rules name a version**, the front's newest. They cannot use
  `releases/latest`, which may be the runtime's. Each [release of the
  front](#releasing-the-front) changes both, in
  [`cli-redirects.yml`](../../.github/workflows/cli-redirects.yml), which finds them by their
  `ref`, `dist_install_sh` and `dist_install_ps1`. It then checks that both addresses give the
  new installers. Prereleases, and versions older than the current one, change nothing.
- **The schema of `rmod.toml`** is for [text editors](mod-config.md#editing-rmodtoml). Its address is in the
  `rmod.toml` of mods, also of published ones, so it has to stay. It leads to the file on `main`, so changing that
  takes no release.
- **Not trusted, for runtimes**: a wrong rule or Worker can stop downloads, or serve an older index
  with its signature, which hides a new version or a yank. It cannot change what is installed,
  which is checked against the signed index.
- **Trusted, for the installers**: nothing checks the script that is run, so whoever can change
  the rules in Cloudflare chooses what new users install.
- **Moving off GitHub**: the files are copied, then the rules and the Worker's source changed, or
  the domain given to what serves them. The front 0.1.0 asks GitHub for archives itself, so the
  releases stay.

### Serving the index

The Worker [`dist-index`](../../workers/dist-index/README.md) reads the index and its signature from
the branch `dist-index`, at `raw.githubusercontent.com`, when it is asked for them. CI needs no secret
of Cloudflare for it, and has no step that can fail after the push.

- **The cache is in front of the Worker** (Workers Cache), so the Worker only runs, and GitHub is only
  asked, when what is kept is older than a minute. A redirect to GitHub would need no Worker, but
  people behind one address would share the limit GitHub sets on it.
- **When GitHub fails or limits the Worker**, the cache goes on giving the last index for up to a
  week. A place of Cloudflare's that has not got the index answers 502, and a front goes on with [the
  index it has](toolchains.md#newer-releases), if any. Each version of the Worker has a cache of its
  own, so this also holds right after deploying one.
- **Two routes, not a custom domain**: the Worker gets the two addresses of the index and nothing
  else. Redirect Rules come before Workers, so none may match these two.
- **How late the index may be**: GitHub lets the files be kept for 5 minutes, and the cache adds one.
  The two files are kept apart from each other, so for that long after a release a front may get a new
  index with the old signature. It refuses it, and succeeds when asked again later.
- **The daily limit**: without a paid plan, an account's Workers answer 100,000 requests a day, cached
  ones included, and the registry's count too. Looking for newer releases takes two, once a day at
  most, so that is some 50,000 people a day.
- **Its logs** say what GitHub answered when it did not give the index, such as `GitHub answered 429`.
- **Not a copy in the Worker** (static assets): it would answer without GitHub, and replace both files at
  once, but each release and yank would have to deploy it, with a Cloudflare token in CI and one more
  step that can fail between the branch and what is served.
- **Going around the Worker**, in an emergency: remove its routes, and add a Redirect Rule from
  `http*://dist.runeengine.org/runtime/index.json*` to
  `https://raw.githubusercontent.com/runeengine/rune/dist-index/runtime/index.json${2}`.

## The book

The guide for users is written in [`book/`](../../book), so that it changes in the same pull
request as the code, and served by GitHub Pages of this repository. A repository has one Pages
site, which is why [the index](#serving-the-index) is served in another way.

[`book.yml`](../../.github/workflows/book.yml) builds the book on pull requests that change it, and
on `main` also publishes it, with GitHub's own actions: there is no key, and no branch with built
files. The job that publishes runs nothing else. Only the book of `main` is published, not one per
version.

## Reproducing a build

- The Rust version is pinned, in a `rust-toolchain.toml` at the root, so that local builds
  and releases use the same compiler. It is raised in a commit like any other change.
- `--locked`: `Cargo.lock` is what was tested.
- Third-party actions are pinned by commit SHA, not by tag.
- Archives are already reproducible (`package-runtime` sorts entries and drops times and
  owners); the executables are not checked for being reproducible.

## Code signing

Runtimes downloaded by the front need no OS code signing (see
[Signing](toolchains.md#signing)), so the first releases are published without it.
Signing goes in build step 4 once certificates exist (Windows: Authenticode, such as with
Azure Artifact Signing; macOS: a Developer ID certificate). It would need secrets in the
build jobs, which then run in an environment of their own.

## The front

The `rune` command is released with [dist](https://github.com/axodotdev/cargo-dist) (formerly
cargo-dist). [`cli-release.yml`](../../.github/workflows/cli-release.yml) is generated by it from
[`dist-workspace.toml`](../../dist-workspace.toml), and started on a tag `cli/v<version>` by
[`cli-tag.yml`](../../.github/workflows/cli-tag.yml):

```text
GitHub Releases, tag cli/v<version>         immutable once published
├── runeengine_cli-<target>.tar.xz (.zip on Windows), and its .sha256    × 4 targets
├── runeengine_cli-installer.sh             Linux
├── runeengine_cli-installer.ps1            Windows
└── sha256.sum, dist-manifest.json
```

The front's version is `runeengine_cli`'s, apart from the runtime's, so that a fix to the front
alone does not publish a new runtime version whose runtime has not changed, which every
machine would then download again (see [Crate versions](toolchains.md#crate-versions)).

### Releasing the front

1. Raise the version of `runeengine_cli`, date its section in
   [`changelogs/front.md`](../../changelogs/front.md), and merge that into `main`.
2. Publish the crate with [`crates.yml`](#publishing-the-front-and-shared-crates).
3. Start [`cli-tag.yml`](../../.github/workflows/cli-tag.yml) on `main`, and approve it. It
   [signs the tag](#signing-the-tag) on the commit the crate was published from, pushes it, and
   starts `cli-release.yml` on it, which asks for no other approval.

4. Once it is published, `dist.runeengine.org/install.sh` and `install.ps1`, which the README and
   the [book](../../book/src/installing.md) give, are changed to it (see [The
   domain](#the-domain)). If only that job fails, use "Re-run failed jobs", or raise the version
   in the targets of the two Redirect Rules by hand: until then they give the version before.

- **Started by `cli-tag.yml`, not by the tag** (`dispatch-releases`): GitHub starts no workflow for
  a tag that another pushes with its own token, but does when asked to. Pushing with a deploy key
  instead would take one more secret that can write to the repository.
- **The tag comes first**, unlike [the runtime's](#starting-a-release), since that is how dist
  works. A build that fails for a passing reason goes on with "Re-run failed jobs". When only a
  new commit can fix it, the version is given up and the next one released, since no tag can be
  moved. If `cli-release.yml` was never started, run `cli-tag.yml` again: it uses the tag that
  exists.
- **Trying it before**: every pull request runs `dist plan`, which also fails when the workflow is
  not what `dist-workspace.toml` generates, but builds nothing. After a change to how the
  front is built, add `pr-run-mode = "upload"` there in the pull request, run `dist generate`,
  and remove both before merging: every target is then built, and published nowhere.
- **The tag is checked** by [`cli-check.yml`](../../.github/workflows/cli-check.yml), a job of ours
  that dist calls: the one the run is on, signed by the [key for
  tags](#signing-the-tag), on a commit CI passed on in `main`, which is the
  one the crate was published from. If it fails, nothing is published. It has to be one of
  `local-artifacts-jobs`: a failure in `plan-jobs` skips the builds, and dist's publishing job
  takes skipped for passed, so it would publish a release without them.

### Working with dist

- **The workflow is never edited**: change `dist-workspace.toml`, or
  [`cli-build-setup.yml`](../../.github/cli-build-setup.yml) for steps before a build, then run
  `dist generate` with the version of dist named there. To raise that version, install the
  new one and run `dist init`.
- **Actions** are pinned in `dist-workspace.toml`. Dependabot raises them in the generated workflow
  alone, which `dist plan` then refuses: raise them in both, in its pull request.
- **Accepted from dist**: every job has a token that can write, and dist is installed by its own
  script, pinned by version and not by hash. What zizmor and actionlint say of the generated
  workflow is ignored in their settings, for that file only.
- **Same oldest systems as the runtime** (see [Supported
  platforms](toolchains.md#supported-platforms)), on native runners. Linux builds run in
  `buildpack-deps:26.04` (Ubuntu 26.04, glibc 2.43) rather than `fedora:44`, since the generated
  workflow needs git in the image. The shell installer refuses an older glibc.
- **Where it installs**: `$RUNE_HOME/bin`, or `~/.rune/bin`, added to `PATH`. A `rune` from
  `cargo install` stays in Cargo's directory, and `PATH` decides which of the two runs.
- **GitHub's "latest" release** becomes the front's when it is released, and the runtime's again
  with the next runtime: dist has no setting for it. So links name a version, or go through
  [the domain](#the-domain), never `releases/latest`.

### Uninstalling it

`rune self uninstall` undoes what dist's installers do, as they have no command for it:

- **The receipt decides**: the installers write `runeengine_cli-receipt.json`, with where they
  installed, in `~/.config/runeengine_cli` (`%LOCALAPPDATA%\runeengine_cli` on Windows), also with
  `install-updater = false`. Only an executable that is where a receipt says is removed. Any
  other belongs to what installed it, which would still list it: the package manager is
  guessed from its path, and only named.
- **Profiles before the executable**: the installer makes shell profiles read its `env.sh`. A
  line left there would fail in every new shell once that file is gone.
- **Data goes by name**: of `~/.rune`, only what Rune writes is deleted, then the directory if
  nothing is left. `RUNE_HOME` may name a directory that has other files. What Rune
  newly keeps there has to be added to `uninstall.rs`.
- **It follows dist's templates**: the paths and lines above are dist's own, not a documented
  format. When raising dist's version, compare `installer.sh.j2` and `installer.ps1.j2`, then
  install and uninstall once.

### What is not there yet

- **Self-update**: a front stays at its version until the installer of a newer one is run.
  dist's own updater is left out: it checks no signature. The front's is to use the
  [runtimes' keys](toolchains.md#the-front), so releases have no `.minisig` until something
  reads them.
- **Integrity**: the shell installer holds the hash of each archive; the PowerShell one checks
  none, and relies on HTTPS. `gh attestation verify <file> --repo runeengine/rune` ties an
  archive to the run that made it.
- **Release notes**: dist writes how to install. It does not find `changelogs/front.md`.
- **Code signing**: what the installers download is not stopped by SmartScreen or Gatekeeper,
  but an archive downloaded with a browser is (see [Signing](toolchains.md#signing)).
- **winget and Homebrew**.
