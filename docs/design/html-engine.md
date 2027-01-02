# An engine of our own for web exports

Status: a design. Until it is built, `rune run` opens such games in the user's browser, and
[`rpak_launcher`](../../crates/rpak_launcher) does nothing. The main parts were
[tried](#what-was-tried) on Linux. What is said of other systems is from [documentation](#sources),
read in January 2027.

How rpaks of the runtime `html`, which are games that [other engines exported for the
web](web-exports.md), are shown natively: without the browser of the user. What such an rpak is, and
what its host promises, is defined there.

## Goal

There are two places to run such a game, and they are different programs:

| | `rune run` | `rpak_launcher` |
|---|---|---|
| For | Trying or playing one rpak | Finding, downloading and playing many |
| The game is in | A native window of its own | The window of the launcher, which is made with Bevy |
| When the game ends | `rune` ends | The launcher goes on, and is back at its portal |

Both are to show the same game in the same way, on every system. So both use the same engine:
**Chromium, as CEF** (the Chromium Embedded Framework), which Rune downloads when it is first
needed.

What the portal looks like, and how it finds and downloads rpaks from a remote index, is not part of
this.

## The engine

- **Downloaded, not shipped**: CEF is about 130 to 170 MB to download for Windows, 110 to 130 for
  macOS and 250 to 330 for Linux. Whoever only runs Rune games never needs it.
- **Handled like a toolchain**: in `~/.rune/engines/html/<version>`, from Rune's own server, with a
  signed index that says the hash of each archive (see [Toolchains](toolchains.md)). It is asked
  about before it is downloaded, as a runtime is.
- **One for both**: `rune` and the launcher use the same directory. They need not be released
  together.
- **Always the newest**: unlike runtimes, which projects pin, a game never chooses its engine. Old
  versions of a browser have known holes, so they are removed once nothing runs with them.

| In the archive | |
|---|---|
| CEF | The files of its "minimal" build |
| `rune-html` | The window of [`rune run`](#rune-run) |
| The program for CEF's other processes | For the launcher. `rune-html` is its own |

### Updates

Pages of strangers run in this engine, so its security updates have to reach users within days. CEF
had a new stable build about every week in late 2026. So updates are made and signed without waiting
for a person.

**Only the engine changes.** CEF is built to be replaced by a newer one: a program says which
version of its API it was built for, and CEF 158 still takes those from 133 on. Neither `rune`,
`rune-html` nor the launcher has to be built or released again.

A scheduled workflow does the rest, every few hours:

1. It reads CEF's [list of builds](https://cef-builds.spotifycdn.com/index.json), and stops if there
   is no newer stable one.
2. It downloads the build for each system, checks it against the hash in the list, and makes [the
   archive](#the-engine).
3. On each system it runs games of real engines in it: they have to start, draw, keep saves and take
   input, and the sandbox has to be on.
4. It signs the archives and the index, and publishes them.

`rune` and the launcher look for a newer index when a game is started, at most every few hours, and
use the new engine from the next start on. Having agreed to the engine once, the user is not asked
again for its updates.

This holds for a new series of CEF too, such as 158 after 156. One comes about once a month, and the
one before soon gets no more updates, so waiting for approval would leave users without them.

A build is not published, and an issue is opened, if:

- a test fails on any system, or
- it no longer takes the version of the API that a `rune-html` or launcher still in use was built
  for. Those then need a release of their own first.

**A key for the engine alone.** Runtimes are only signed after [a maintainer
approves](releasing.md), and that stays so. The engine gets a key of its own, in an environment of
its own that only takes the workflow on `main`:

- `rune` and the launcher take this key for engines and nothing else. Whoever gets hold of it cannot
  sign a runtime.
- The job that holds it runs nothing that was downloaded: the tests are in other jobs, without the
  key.
- As for runtimes there is a second key, kept offline, so that the first can be replaced.

**What it costs**: whoever takes over the repository's CI, or CEF's own server, can give users an
engine of theirs, and no person looks at it first. CEF's list has only SHA-1 hashes and no
signatures, so they show a broken download and not a false one. Against that stands an old engine
with holes that everyone can read about, for as long as nobody approves. That happens more easily.

**When updates stop**: the index has the date of the last time the workflow ran, and the oldest
version that is still allowed. If that date is more than 14 days ago, or the engine is older than
what is allowed, the game is not started in it. `rune run` and the launcher then offer the user's
browser, which updates itself. `--offline` only warns, as the network is then left out on purpose.

### Codecs

The builds that CEF offers have no AAC or H.264, which are patented. GDevelop's example "Platformer"
plays without two of its sounds for that reason. Ogg Vorbis, Opus, MP3, VP9 and AV1 are to be used
by authors, and the book is to say so. Builds of our own with these codecs would take a licence for
them, and hours of building for each update.

## What both share

- **The files** are served over HTTP on this machine, as now, with [the same
  addresses](web-exports.md#the-address). Names below `localhost` work on every system, as Chromium
  looks them up itself.
- **Each game has a store of its own** for its saves and the cache, by [its
  identity](web-exports.md#identity).
- **The sandbox of Chromium is on**, always. Without it, a hole in the engine gives a game all that
  the user can do. Where it cannot be turned on, the game is not started.
- **A page gets nothing that a browser would not give it**. Downloads, other windows and going to
  other sites are refused; a link to one is opened in the user's browser after a question that shows
  its address.
- **No connections of the engine's own**: Chromium looks for updates, and lists of bad sites, by
  itself. These are turned off, as they have no use here. There is no one switch for it: in CEF 154,
  sign-in, the search engine and the time each asked Google until they were turned off by name. Each
  new series has to be checked for others, which is a test for [the workflow](#updates).

Serving from a scheme of ours, such as `rpak://game/`, would need no port. In WebKit such a page
cannot have [threads](web-exports.md#threads), and with CEF it was not tried. HTTP is there already,
so it stays.

## `rune run`

`rune` starts the server, and then `rune-html` with the address, the store and the title. That makes
one window with CEF's own view in it. So far this is on Linux only, and with an engine that is built
by hand (see [its README](../../crates/rune_html/README.md)). Without one, the game is opened in the
browser.

- **`rune` itself gets no new dependency**. It starts a program, as it does `rune-rt`.
- **When the window is closed**, `rune-html` ends, and `rune` with it. The other way around, `rune`
  holds the standard input of `rune-html` open, which closes the window once that ends. So no window
  is left if `rune` is killed.
- **The title** is that of the project. The window starts at 1280×720, can be resized, and F11 makes
  it fullscreen.
- **The store** is `~/.rune/html/<id>`. `rune` can remove it, which it cannot do with saves in the
  user's browser. `rune self uninstall` does so, after a question that says it.
- **Developer tools** open with F12, and Ctrl+R reloads, but only for a project directory: who plays
  an rpak has no use for them.
- **`--web`** opens the game in the user's browser, as now. The saves are then others.
- **An address that the game wants to open** is only printed for now. The question
  [above](#what-both-share) is to be made.

CEF has two styles of browser. In the plain one, "Alloy", a page cannot capture the mouse. So the
window has the one of Chrome, which can, and tells the user that Esc ends it. It also brings all the
commands of Chrome, such as Ctrl+T for a tab: `rune-html` refuses every one.

A project directory can still be changed while it runs: reloading shows the changes.

## The launcher

The launcher is a Bevy app that stays open. A game is one of its screens:

```text
portal ──start──> game ──ends, or the player leaves──> portal
```

- **CEF draws into memory**, and Bevy shows the result as a texture that fills the window. Keys, the
  mouse and text go the other way. [`bevy_cef`](https://github.com/not-elm/bevy_cef) does this, for
  the version of Bevy that Rune uses.
- **Bevy can draw over the game**: a menu to go on, change the volume or leave, without the game
  knowing.
- **Leaving** removes the page. Its processes end, and the launcher shows the portal where it was.
  It first gives the page a moment to finish saving.
- **A game that hangs or crashes** does not take the launcher with it: Chromium runs each page in
  another process. The launcher shows the portal and says what happened.
- **The server** runs inside the launcher, for as long as the game does.
- **One game at a time**, at first.
- **The stores** are in `~/.rune/launcher/html/<id>`. CEF lets only one process use a directory of
  stores, so they are not those of `rune run`. They are profiles of `bevy_cef`, one for each game,
  and the portal can remove them.
- **Before a game starts** the portal shows its full name, where it is from and, for `network =
  true`, that it goes online.

### Leaving a game

The player has to be able to leave whatever the game does, so the launcher takes some input before
the game sees it: a key, and a button of gamepads, that open its menu. Esc is not that key, since
games use it. Which ones it is to be, is decided with the portal.

### Capturing the mouse

Games in first person hide the mouse and read how it moves. CEF cannot do this when it draws into
memory: the page's request always fails. So the launcher does it:

1. A script of ours, which is run before those of the page, answers the page's request.
2. Bevy locks the cursor to the window.
3. How the mouse moves is passed to the script, which gives it to the page as the event that a
   browser sends.
4. Esc ends it, as in a browser.

This script is the only thing that is added to a page, and capturing the mouse the only thing it can
ask of the launcher. What comes from it is treated as anything a game says: as untrusted.

`rune-html` has a native window, where CEF does this itself.

### Fullscreen

A page that asks for fullscreen gets all of the launcher's window, which it has anyway. The launcher
then makes its window fullscreen.

## The sandbox

It is not on by itself, and takes something else on each system:

| System | |
|---|---|
| Windows | CEF's `bootstrap.exe` has to start the program, which is then built as a DLL. That changes how the launcher is built |
| macOS | The program for CEF's other processes is linked with CEF's sandbox |
| Linux | `chrome-sandbox`, which belongs to root and has the SUID bit. What is unpacked in a home directory cannot have that. Chromium can also use namespaces of the user, which some distributions restrict |

`bevy_cef` leaves it off on Windows and Linux unless told otherwise. This has to be solved [before
anything is released](#steps), and Linux is where it is least clear.

## In the code

| Where | What |
|---|---|
| [`rpak_site`](../../crates/rpak_site) | The contract, as now |
| [`rpak_saves`](../../crates/rpak_saves) | Which game an rpak is, by its [identity](web-exports.md#identity), and which saves a file has. Listing and removing them is to follow with the launcher |
| [`rpak_html_server`](../../crates/rpak_html_server) | The server, and the address of a game. |
| `rune_html`, a new executable | The native window, with [`cef`](https://github.com/tauri-apps/cef-rs) |
| `rune_cli` | Getting the engine, starting `rune-html`, asking in the terminal |
| `rpak_launcher` | The game as a screen: `bevy_cef`, capturing the mouse, the menu |

The two shared crates `rpak_saves` and `rpak_html_server` do not know each other. `rpak_saves` makes
the hash that stands for a game. Its caller gives that to `rpak_html_server`, which makes the
address from it, and names the store after it.

- **Saves are not only for a server**: the launcher lists and removes them while no game runs.
- **Questions are left to the caller**: `rpak_saves` says that there is something to ask, and is
  told the answer. `rune` asks in the terminal, and the launcher in its window.

### Building without CEF

The crate `cef` downloads all of CEF when it is built, which is hundreds of MB. Who builds Rune, and
most jobs of CI, have no use for that. So it is behind a feature, `cef`, which is off by default:

- `rune_html` has its executable only with the feature.
- `rpak_launcher` builds without it too, and then says that it cannot run games of `html`.
- CI builds both with the feature in a workflow of its own, when they change, and downloads CEF each
  time. A cache would take much of the space that GitHub gives the repository.

Leaving them out of `default-members` would not do: CI builds the whole workspace. In a workspace of
their own they would have another `Cargo.lock`, and the [check of
versions](toolchains.md#keeping-releases-in-lockstep) would not see them.

## Why not

- **The web view of the system** (WebView2, WKWebView, WebKitGTK, through `wry`): nothing to
  download or update. But it is laid over the launcher's window, so Bevy cannot draw over a game. On
  Linux that only works with X11, and the launcher crashed when a game was closed. Games would also
  differ between systems. It remains the way out if [updates](#updates) turn out to be too much.
- **Chrome or Chromium started with `--app`**: it is the quickest way to a window without the parts
  of a browser, and it works. But the launcher cannot have it inside its window, so there would be
  two engines. It can stand in for `rune-html` while that is built.
- **Servo**: written in Rust, a fraction of the size, and made to be embedded. In mid-2026
  IndexedDB, which Godot keeps saves in, was still behind a setting. It is the first to look at
  again: only `rune-html` and the screen of the launcher know the engine.
- **A window of its own for each game of the launcher**: simpler, and CEF could capture the mouse
  itself. But the game would not be in the launcher, which could not draw over it or keep the player
  from losing one window behind another.
- **CEF's own window inside that of the launcher**: on Linux only with X11, and again nothing can be
  drawn over it.

## Steps

1. Done: `rpak_saves` and `rpak_html_server`, moved out of `rune_cli`. Nothing changed for users.
2. Done on Linux: `rune-html`, and `rune run` with an engine that is built by hand.
3. The sandbox, on all three systems. Nothing is given to others before.
4. The engine's archives, its index and key, and [the workflow](#updates) that updates them.
5. The game as a screen of the launcher, once there is a portal to come back to.

### What was tried

In January 2027, on Linux with X11 and without a graphics card. The first and last had no sandbox:

| With `bevy_cef` 0.15.1, Bevy 0.20 and CEF 154, in one window | |
|---|---|
| From a portal to a game and back, three times, with two games | Works. The Bevy app goes on |
| Godot 4.4.1 with threads, GDevelop's "Platformer" | Start |
| Saves of Godot's | There when the game is started again, in a profile of its own |
| Text by Bevy over the game | Shown |
| Keys, clicks, fullscreen | Reach the page |
| Capturing the mouse | Fails by itself. Works with a script as [above](#capturing-the-mouse), on a small page of ours |
| Sounds in AAC | Not played |
| The same program with CEF 158 in place of 154, not built again | Starts. Clicks, keys, fullscreen and capturing the mouse work, on the same page |

| With `rune-html`, CEF 154 and the sandbox on, as a user who may have namespaces | |
|---|---|
| Godot 4.4.1 with and without threads, GDevelop's "Platformer" | Start. Godot's saves are there the next time, also after `rune` was killed |
| Capturing the mouse, fullscreen, questions of the page | Work, on a small page of ours |
| Other sites, other windows, downloads, commands of Chrome | Refused |
| Connections of the engine's own | None left in 40 seconds |
| Without namespaces, or as root | The game is not started |

| Otherwise | |
|---|---|
| A Chromium window with `--app`, for `rune run` | Godot with threads starts and keeps its saves. The process ends with its window |
| WebKitGTK by `wry` in Bevy's window | Shows the game. The app crashes when the game is closed |
| Godot with threads in WebKitGTK | Only with `JSC_useSharedArrayBuffer=1` in the environment, and only over HTTP |

### To be tried

| | If it does not work |
|---|---|
| How fast a game is when CEF draws into memory, on real graphics cards. `bevy_cef` only shares textures with the graphics card on macOS, and copies each frame elsewhere | Share them there too, or a window of its own for games |
| The sandbox, [by system](#the-sandbox) | No release on that system |
| Capturing the mouse in games of real engines | Change CEF |
| Gamepads, and that the launcher can take their input first | |
| Windows and macOS, all of it | |
| Wayland, which `bevy_cef` says it supports | |

## Open questions

- **How Rune games are shown in the launcher**: [Toolchains](toolchains.md#its-screens-are-an-rpak)
  has the launcher start a runtime as another process, since each game chooses its version. Such a
  game is not inside the launcher's window as one of `html` is.
- **Which series of CEF to follow**: several get stable builds at a time, and the newest is not
  always the one that was updated last.

## Sources

- bevy_cef: [source](https://github.com/not-elm/bevy_cef), 0.15.1
- CEF: [builds](https://cef-builds.spotifycdn.com/index.html), and the documentation of [the
  sandbox](https://chromiumembedded.github.io/cef/sandbox_setup) and
  [codecs](https://bitbucket.org/chromiumembedded/cef/wiki/BranchesAndBuilding)
- Servo: [its blog](https://servo.org/blog/)
- wry: [source and documentation](https://docs.rs/wry), 0.58.3
- WebKit: the bugs on [names below `localhost`](https://bugs.webkit.org/show_bug.cgi?id=160504) and
  [`SharedArrayBuffer`](https://bugs.webkit.org/show_bug.cgi?id=269208)

Of the documentation of CEF, Servo and WebKit, only summaries were read.
