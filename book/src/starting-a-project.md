# Starting a project

`rune new` starts a project in a new directory:

```sh
rune new my_game
```

It makes:

- `rune.toml`, which [describes the project](running-a-project.md#runetoml). The Rune version it
  works with is that of the newest installed runtime; without one, it is left out, and the project
  runs with any.
- `assets`, an empty directory for the project's assets.
- `.gitignore`, which keeps the files `rune pack` makes out of Git.

The project is named as its directory. To give it another name, use `--name`:

```sh
rune new my_game --name "My Game"
```

To start a project in a directory that is there, such as a repository you cloned, use `rune init`
in it. It keeps the files that are there, and refuses a directory that has a `rune.toml`.

A new project has no mods yet, so running it does nothing: name them under `[mods]` in `rune.toml`,
or [write one](writing-a-mod.md).

## From a template

`--template` starts from a copy of a project that is there, in a Git repository. It needs
[Git](https://git-scm.com/):

```sh
rune new my_game --template owner/repo
rune new my_game --template https://git.example.com/owner/repo --tag v1.0
```

`owner/repo` is a repository on GitHub. For any other, give its URL, or its path, such as
`./my_template`. `--tag` picks a tag or branch; without it, the default branch is copied.

All its files are copied, such as its README and license, but not its history or submodules. In
`rune.toml`, only the project's name is changed.

Any repository with a `rune.toml` at its root can be a template: there is nothing to add to it.
Mods it takes by `path` have to be in the repository too.

Copying a template runs nothing of it. `rune run` and `rune pack` then build its mods written in
Rust, which runs code of theirs outside of the runtime: look at templates you do not trust first,
or use `--no-build`.
