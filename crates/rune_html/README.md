# rune_html (`runeengine_html`)

`rune-html`, the window in which `rune run` shows games that an engine such as Godot, Unity or GDevelop
exported for the web. It has an engine of its own, CEF, which is Chromium. The design is in
[`docs/design/html-engine.md`](https://github.com/runeengine/rune/blob/main/docs/design/html-engine.md).

It is not in a release yet, and only works on Linux.

## Trying it

```sh
cargo xtask html-engine ~/html-engine      # downloads CEF, hundreds of MB
RUNE_HTML_ENGINE=~/html-engine rune run my_game
```

- **The window** shows one game. F11 makes it fullscreen. For a project directory, Ctrl+R reloads it and
  F12 opens the developer tools.
- **Saves** are in `~/.rune/html/<id>`, and not those that the game has in a browser.
- **The sandbox of Chromium** is always on. On Linux it takes namespaces of the user. Where those are
  restricted, as on Ubuntu since 23.10, `chrome-sandbox` in the directory of the engine has to belong to
  root and have mode 4755. Otherwise the game does not start, and neither does it for root.
- **`RUNE_HTML_SOFTWARE=1`** lets games draw without a graphics card, in tests and virtual machines.

## Building

The executable takes the feature `cef`, so that building the workspace does not download CEF. Its tests
need what the task above makes:

```sh
RUNE_HTML_ENGINE=~/html-engine cargo test -p runeengine_html -- --include-ignored
```
