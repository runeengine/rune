# Games of other engines

`rune` can also run and pack games made with another engine, if that engine exports them for the
web, as Godot, GDevelop and Unity do. What it exports goes into a project as it is. The game runs in the
browser, and needs no runtime of Rune.

> **Experimental.** What is written here may still change, so do not publish games this way yet. It is
> not in a release of `rune` either: 0.1.3 does not have it, so
> [build `rune` from source](installing.md#the-rune-command).
>
> Games of Godot 4.4 and GDevelop 5 were tried, on Linux with Chromium. Unity, Firefox, Safari and macOS were not.

Such a game is run as its engine made it. It cannot have [mods](writing-a-mod.md), and mods cannot
change it.

## Making a project of a game

Make a directory for it, beside the project of the engine and not in it:

```text
my_game/
├── rune.toml
└── assets/        what the engine exports goes here
```

Write this in `rune.toml`:

```toml
[project]
name = "my_game"
title = "My Game"
version = "0.1.0"

[compat]
html = "1"
```

`html` stands where other projects have `rune`. If both are there, `rune run` takes it for a
[project of Rune](running-a-project.md).

Then export the game for the web into `assets`, so that the page that starts it is `assets/index.html`:

- **Godot**: add the preset "Web" and export the project to `assets/index.html`. See
  [Exporting for the Web](https://docs.godotengine.org/en/stable/tutorials/export/exporting_for_web.html).
  Godot 4 cannot export projects in C# for the web.
- **GDevelop**: export it as an HTML5 game to a local folder, which is `assets`. See
  [its guide](https://wiki.gdevelop.io/gdevelop5/publishing/html5_game_in_a_local_folder/).

## Running it

```sh
rune run my_game
```

This opens the game in your browser, and serves it on your machine only, until you press Ctrl+C. After
exporting again, reload the page.

## Settings

Some games need more in `rune.toml`. Each of these can be left out:

```toml
[runtime.html]
entry = "index.html"
cross-origin-isolated = false
network = false
```

- **`entry`** is the page that starts the game, by its path in `assets`.
- **`cross-origin-isolated`** has to be `true` for games that use threads. In Godot, that is the option
  "Thread Support" of the preset, which is off unless you turn it on. Without this setting, such a game stops with a
  message about Cross-Origin Isolation or `SharedArrayBuffer`.
- **`network`** has to be `true` for games that connect to other sites, such as for a list of high
  scores. Otherwise the browser refuses it. `rune rpak inspect` shows this setting to those who get the game.

## Packing it

```sh
rune pack my_game
```

This makes `my_game-0.1.0.rpak`, one file with the whole game, and says what is wrong if the game could not
run. Whoever has `rune` can play it:

```sh
rune run my_game-0.1.0.rpak
```

Hidden files are left out, as are those that
[`.rpakignore`](https://github.com/runeengine/rune/blob/main/docs/spec/rpak.md#assets) names.

## Saves

What a game saves is kept in the browser, apart from every other game:

- **In another browser** it is not there, nor after you clear the data of sites.
- **Of a directory**, the saves belong to where it is: after you move or rename it, the game starts anew. Move it back
  to have them again.
- **Of an `.rpak` file**, they belong to the name in `rune.toml`, wherever the file is. Any file can have that name, so
  if it is not one you ran before, `rune` asks whether to continue with the saves. Say yes to an
  update of the same game. Otherwise, say no: the game gets saves of its own, and the others are kept.

So keep `name` the same in every version of your game, or players lose sight of their saves.

If `rune` says that it cannot serve the game at a port, the game is probably running in another terminal. It does
not take another port, as the saves would not be there.
