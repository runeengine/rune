# Web exports in the launcher

Status: a design. [`rpak_launcher`](../../crates/rpak_launcher) does nothing yet. Some of it was
[tried](#what-was-tried) on Linux. What is said of other systems is from [documentation](#sources),
read in January 2027.

How the [rpak launcher](toolchains.md#the-rpak-launcher) runs rpaks of the runtime `html`, which are
games that [other engines exported for the web](web-exports.md). What such an rpak is, and what its
host promises, is defined there. This is only about the host in the launcher.

## Goal

A player opens an rpak, and the game is in a window of its own, like any other program. They need
not know that it is a web page. That also solves what `rune run` cannot, as the browser is not its
own:

| | `rune run` | The launcher |
|---|---|---|
| Where the game is | A tab of the user's browser | A window of its own |
| When the game is closed | Unknown: it stays until Ctrl+C | Everything of it ends |
| Removing its saves | By hand, in the browser | In the launcher |
| Which engine shows it | Any browser the user has | The web view of the system |

Finding and downloading rpaks, and the launcher's own screens, are not part of this.

## In short

- Each running game is **a process of its own**, started by the launcher, with one window.
- The window shows the page in **the web view of the system**, through
  [`wry`](https://github.com/tauri-apps/wry).
- The same process **serves the files over HTTP** on this machine, with the code `rune run` uses.
- Each game has **a store of its own** for what it saves, which the launcher can remove.

```text
rpak_launcher ── starts ──> rpak_launcher, for one game
                              ├─ server at 127.0.0.1:<port>   the files and headers of rpak_site
                              └─ window with a web view       store: <id>
```

## A process for each game

The launcher starts its own executable again, with an argument that is not for users. It does the
same for a Rune game with `rune-rt`, so to the rest of the launcher both are a process that runs
until the game is closed.

- **Closing the window ends the process**, and the server with it. Nothing is left running.
- **A game that hangs or crashes** takes neither the launcher nor another game with it.
- **Settings of a web view are for a whole process**: [threads on Linux](#threads) need one that
  other games should not have.
- **One process for each store**: a lock on the store is held while the game runs. Starting a game
  that runs already brings its window to the front.

## The web view

| System | Engine | If it is missing |
|---|---|---|
| Windows | WebView2 (Chromium) | Part of Windows 11, and on most machines with 10. Otherwise the launcher says so, and where to get it |
| macOS | WKWebView (WebKit) | Always there. [Stores](#saves) need macOS 14 |
| Linux | WebKitGTK | A package the launcher depends on |

- **Why that of the system**: it is small, and gets its security updates with the system. Games are
  code of strangers, so an engine that the launcher ships would have to be updated within days, each
  time.
- **What it costs**: the same game can behave differently on each system. Sound and video depend on
  the codecs that are there, and WebKitGTK has trouble with some graphics drivers.
- **The way out** is the user's browser: when the web view is missing or a game does not work in it,
  the launcher offers to open the game there, as `rune run` does. Its saves are then others, and it
  says so.

## The address

The page is at `http://127.0.0.1:<port>/`, followed by its `entry`. The port follows from the
[identity](web-exports.md#identity), as for `rune run`.

- **Not `<id>.localhost`**, which `rune run` uses: macOS before 26 may not find such names. In the
  user's browser the name is what keeps games apart. Here their stores do, so two games with the
  same port do not see each other's saves either.
- **The same port each time**, since saves are kept by address inside of a store too. If it is
  taken, the game is not started, and the launcher says why.
- **Requests with another `Host` are refused**, as by `rune run`.

[The contract](web-exports.md#an-origin-of-its-own) asks for an origin that no other game has. It is
to ask for an origin *or a store*: what it is for, that games find their saves and not those of
others, holds with either.

### Why HTTP, and not a scheme of ours

Web views can also ask the program for files, at addresses such as `rpak://game/index.html`. No port
would be needed, and no other program could read the files. But:

- **Threads do not work**: on Linux such a page is not isolated, whatever headers it is sent, and
  Godot's exports with threads refuse to start.
- **It is another origin on each system**: `rpak://game`, but `http://rpak.game` on Windows.
- **It would be a second host** to keep to the contract, next to the one there is.

That another program of the same user can read the files of a running game is no loss: it can read
them from the disk.

## Saves

The store of a game has all that its page saves, and the cache of the web view. Which one a game
gets follows from the same `<id>` as its address, and so from [the
identity](web-exports.md#identity).

| System | The store |
|---|---|
| Windows, Linux | The directory `~/.rune/launcher/html/<id>` |
| macOS | A data store of WebKit's with `<id>` as its identifier (it has 16 bytes, as that needs). Where it is kept is up to the system |

- **Files that are not from a registry** get [the saves of their
  name](web-exports.md#saves-of-files) by the same rules, with the same question, in a window
  instead of a terminal. It again has no default. The launcher remembers the answers in a file of
  its own, next to the stores.
- **Not shared with `rune run`**, whose saves are in the user's browser. Neither can read those of
  the other.
- **Removing saves** removes the store, after asking, and only while the game is not running. On
  Windows the web view goes on for a moment after the window is closed, so this waits for it. What
  is remembered of files stays, so that no other file takes the place of one.
- **Removing a game** keeps its saves, unless told otherwise. What is kept can be seen and removed
  later.
- **`rune uninstall` does not touch them**: they are the launcher's. Uninstalling the launcher has
  to ask about them, and on macOS to remove the stores through WebKit.

Backing up saves, or moving them to another machine, is not possible: what is in a store is the web
view's own format, which differs between systems.

## Threads

WebKitGTK does not give a page shared memory even when it is isolated. It does with
`JSC_useSharedArrayBuffer=1` in the environment, which the process sets before it makes the web
view, and only for games with `cross-origin-isolated = true`. It is not a documented setting, so a
test has to notice when it stops working.

Windows should need nothing, as its engine is Chromium. macOS is [to be tried](#to-be-tried).

## What a game can do

[As in a browser](web-exports.md#trust), a page cannot get at files or programs. The launcher must
not open a way that the browser keeps closed:

- **No channel to the launcher**: no script is added to the page, and no messages from it are
  listened to. A game cannot tell that it is in the launcher.
- **Permissions**: capturing the pointer and playing sound are allowed without a question, as games
  need them. All else is refused, as the headers already ask for.
- **The window stays at the game**: going to another site is refused. A link to one, over HTTPS, is
  opened in the user's browser after a question that shows its address, one at a time.
- **No other windows, and no downloads**. Games that export levels or screenshots cannot do so at
  first.
- **Developer tools** only when the launcher is started with an option for authors.

The title of the window is that of the project, which anyone can choose, so before a game is started
the launcher shows its full name and where it is from.

Before the start the launcher also says "Goes online" for `network = true`. Without it, nothing is
said: [it must not promise](web-exports.md#network) that a game sends nothing.

## The window

- **Size**: 1280×720 at first, or smaller to fit the screen, and then as the user left it. It can be
  resized, as exports fit themselves to the page.
- **Fullscreen** when the game asks, and with F11. Esc leaves it.
- **Closing** is not delayed by the page: a page that asks whether to leave could keep a window
  open. Games write their saves a moment after the player saves, so the web view is given a second
  to finish.
- **Errors**: if the page does not load or the engine crashes, the window says so, and offers to
  start again or to open the game in the browser.

## In the code

| Where | What |
|---|---|
| [`rpak_site`](../../crates/rpak_site) | The contract, as now |
| A new shared crate, `rpak_host` | The server, addresses and which saves a file has, moved out of `rune_cli` (`html.rs`, `html_saves.rs`) |
| `rune_cli` | Opening the browser, and asking in the terminal |
| `rpak_launcher` | The process, the window, the stores, and asking in a window |

`rpak_host` leaves asking to its caller: it says that there is something to ask, and is told the
answer. It is not part of `rpak_site`, which has no server and runs on Workers.

`rune_cli` gets no window. It would need the packages of the web view to build and, on Linux, to
run, also for those who only make mods.

## Why not

- **A window in the launcher's own process**: see [above](#a-process-for-each-game).
- **Chromium shipped with the launcher** (CEF, Electron): games would behave the same everywhere.
  But it is over 100 MB, and its security updates would be ours to ship. If WebKitGTK turns out too
  weak for games, this can come back for Linux alone: the address and the files stay the same.
- **Tauri**: it is made for programs whose screens are web pages with a channel to the program. Here
  the page is a stranger's, and `wry`, which it is built on, is all that is needed.
- **Only the user's browser**: this is what `rune run` does, with the gaps [above](#goal).

## Steps

Each is of use without the next:

1. Move the server out of `rune_cli` to `rpak_host`. Nothing changes for users.
2. `rpak_launcher <file.rpak>` runs an rpak of `html` in a window, with the question about saves.
   Others are refused for now.
3. Try it on Windows and macOS ([below](#to-be-tried)).
4. Removing saves, once the launcher has screens to do it in.

Step 2 does not wait for the registry, nor for the launcher's screens, which have [an order of their
own](toolchains.md#its-screens-are-an-rpak).

### What was tried

In January 2027, on Linux with WebKitGTK 2.52.6, without a screen or a graphics card. A small
program in Python showed the page, not `wry`:

| | |
|---|---|
| Godot 4.4.1 without threads, GDevelop's "Platformer" | Start, and keep their saves after a restart |
| Godot 4.4.1 with threads | Starts with `JSC_useSharedArrayBuffer=1`, and not without |
| The same over a scheme of ours | Does not start with threads, even with that setting. Without threads it does |
| `127.0.0.1` with a port | Is a secure context, and isolated with the headers |
| The same address with another store | Starts without the saves of the first |
| wasm compressed with gzip and Brotli, a place in a long sound, workers from `blob:` | Work |
| Connecting to another site with `network = false` | Refused |
| Sounds in AAC | Not played, as the machine lacks the codec |

### To be tried

| | If not |
|---|---|
| How fast games are in WebKitGTK, on real graphics cards | Chromium for Linux, or the browser |
| Threads in WKWebView | Such games open in the browser on macOS |
| `127.0.0.1` as a secure context in WKWebView | `localhost` with the port |
| WebView2 with a store for each game: starting time, and removing one | |
| Gamepads, fullscreen and capturing the pointer, on each system | |
| Saving right before the window is closed | Wait longer |

## Open questions

- **macOS before 14** has one store for a whole program. Either such games open in the browser
  there, or the launcher needs macOS 14.
- **How Linux gets the launcher**: WebKitGTK is best left to the packages of the distribution, which
  says much about the form the launcher is released in.

## Sources

- wry: [source and documentation](https://docs.rs/wry), 0.58.3
- WebKit: [Building Profiles with new WebKit
  API](https://webkit.org/blog/14423/building-profiles-with-new-webkit-api/), and the bugs on [names
  below `localhost`](https://bugs.webkit.org/show_bug.cgi?id=160504) and
  [`SharedArrayBuffer`](https://bugs.webkit.org/show_bug.cgi?id=269208)
- WebView2: [user data
  folders](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/user-data-folder) and
  [the
  runtime](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/evergreen-vs-fixed-version)
- Tauri: [Linux graphics issues](https://v2.tauri.app/develop/debug/linux-graphics/) (of these
  pages, only summaries were read, other than wry's source)
