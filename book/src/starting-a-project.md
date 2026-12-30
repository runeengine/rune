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

The project has no mods yet, so running it does nothing: name them under `[mods]` in `rune.toml`,
or [write one](writing-a-mod.md).
