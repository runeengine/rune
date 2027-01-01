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

### Completion

Shells can complete the subcommands and options of `rune`, by a script it prints. Add the line for
yours to the file named, and open a new terminal:

| Shell | File | Line |
|---|---|---|
| PowerShell | `$PROFILE` | `rune completions powershell \| Out-String \| Invoke-Expression` |
| Bash | `~/.bashrc` | `source <(rune completions bash)` |
| Zsh | `~/.zshrc`, after `compinit` | `source <(rune completions zsh)` |
| fish | `~/.config/fish/config.fish` | `rune completions fish \| source` |
| Elvish | `~/.config/elvish/rc.elv` | `eval (rune completions elvish \| slurp)` |

Tools that complete commands in several shells read a file instead. Write it again after updating
`rune`:

- **[carapace](https://carapace.sh/)**: `rune.yaml` in `carapace/specs`, in the directory for configs.
  On Linux:

  ```sh
  mkdir -p ~/.config/carapace/specs
  rune completions carapace > ~/.config/carapace/specs/rune.yaml
  ```

  On Windows, in PowerShell:

  ```powershell
  mkdir -Force $env:APPDATA\carapace\specs
  rune completions carapace | Set-Content $env:APPDATA\carapace\specs\rune.yaml
  ```

- **[inshellisense](https://github.com/microsoft/inshellisense)**: `rune.js` in
  `~/.fig/autocomplete/build`, made by `rune completions inshellisense`. That directory also needs a
  `package.json` with `{"type":"module"}`, and an `index.js` that names the command. If there is one,
  add `"rune"` to its list, or else write:

  ```js
  export default ["rune"];
  export const diffVersionedCompletions = [];
  ```

- **[usage](https://usage.jdx.dev/)**: any file, made by `rune completions usage`. It can make
  documentation of it too.

None of them complete `+TOOLCHAIN`, nor names that depend on the project, such as those of its mods.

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
