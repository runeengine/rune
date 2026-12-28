# Installing Rune

Rune comes in two parts: the `rune` command, and the runtimes it runs projects with. Several
versions of the runtime can be installed side by side.

## The `rune` command

On Linux:

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://dist.runeengine.org/install.sh | sh
```

On Windows, in PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://dist.runeengine.org/install.ps1 | iex"
```

It is installed in `~/.rune/bin`, which is added to `PATH`: open a new terminal to use it.

To build it from source instead, as is needed on macOS for now, with
[Rust](https://rustup.rs/) 1.100 or newer:

```sh
cargo install --locked --git https://github.com/runeengine/rune runeengine_cli
```

To uninstall it:

```sh
rune self uninstall
```

When Cargo or another package manager installed it, this removes nothing, and says which command
does. Otherwise it also asks whether to delete the runtimes, mods and registry tokens in `~/.rune`;
answer `n`, or pass `--keep-data`, to keep them.

To see what it would remove first, without removing anything, add `--dry-run`.

## A runtime

Runtimes are downloaded ready to run, and their signature is checked:

```sh
rune toolchain install 0.0
```

This installs the newest version that matches `0.0`. To see what is installed:

```sh
rune toolchain list
```

Runtimes are built for:

| Platform | Architecture | Oldest supported |
|---|---|---|
| Windows | x64, Arm | Windows 11 26H2 |
| macOS | Apple silicon | macOS 27 |
| Linux | x64, Arm | glibc 2.43 (Fedora 44, Ubuntu 26.04) |

New versions of the runtime and of `rune` are not built for macOS for now: 0.0.2 is the newest
runtime there.
