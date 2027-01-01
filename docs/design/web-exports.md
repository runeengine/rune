# Running web exports of other engines

Status: a prototype. `rune run` and `rune pack` do what is said here; the launcher and the registry do
nothing of it yet. What is said here of other engines and hosts is from [their documentation](#sources),
read in December 2026, or was [tried](#what-was-tried).

How an rpak can hold a game that another engine exported for the web, such as Godot, Unity or
GDevelop, and how that is run. It is not [Rune in a browser](web.md), which runs Rune projects.

## Goal

Engines that export for the web all make the same thing: a directory with an `index.html`, which a
browser runs. A runtime that does no more than open such a directory runs the games of all of
them, without knowing any.

[The manifest of an rpak](rpak-format.md) can name other runtimes than Rune already. This adds the
first one, called `html`: not `web`, since `rune run --web` and [the web prototype](web.md) mean Rune in a
browser.

What it gives a game is what comes with an rpak: one file with a name and version, that is shared, and
later published, installed and started as any other.

**What it does not give**: such a game is a closed box. It has no mods, its assets cannot be
replaced, and [what mods expose to projects](mod-config.md) means nothing to it. This is for having
more to run in the rpak launcher, not a second way to make Rune projects.

## In short

```toml
# rune.toml, which is rpak.toml in the archive
[project]
name = "@alice/platformer"
title = "Platformer"
version = "1.0.0"

[compat]
html = "1"

[runtime.html]                 # optional, as is each field
entry = "index.html"           # in assets; this is the default
cross-origin-isolated = false  # true for games with threads
network = false                # true for games that go online
```

```text
rune.toml
assets/index.html              what the engine exported, as it is
assets/game.wasm
assets/game.pck
```

`rune run` serves `assets` at an address that only this game has, and opens it in the browser.
`rune pack` makes an rpak of it. Neither needs a toolchain of Rune.

## The version

`html = "1"` is the version of [what the host promises](#what-the-host-provides), which this document
defines. It is not that of a browser or an engine.

- **1.1 adds** something a game can ask for. A game that needs it says `html = "1.1"`, and a host that
  only has 1.0 refuses it.
- **2.0 takes something away**, or changes it.

Which browser features a game needs, such as WebGPU, is not covered: a host cannot promise what
the browser of the user has, and exports check that themselves.

## The manifest

| Field of `[runtime.html]` | Default | |
|---|---|---|
| `entry` | `"index.html"` | The page to open: a relative path inside `assets` |
| `cross-origin-isolated` | `false` | Whether to send the headers that [threads](#threads) need |
| `network` | `false` | Whether the game may [connect to other sites](#network) |

- **`[compat]` has to name `html`** for `rune run` to use it. Without `[compat]` any runtime will do
  by the rules of the format, and `rune` goes on taking that to be itself.
- **`[mods]` has to be empty**. Nothing would load them, and leaving them out in silence would run
  something else than the author made.
- **With both `rune` and `html`**, `rune run` uses `rune`.
- **`rune pack` refuses fields it does not know** in `[runtime.html]`, so that a misspelled one is
  noticed. When running they are ignored: `[compat]` says whether the host is new enough.

There is no field for the engine. Nothing would act on it, and a wrong one would go unnoticed.

## What the host provides

Whatever runs these games, be it `rune run`, the rpak launcher or a site, does all of this. It is version 1.0.

### Files

- Every file in `assets` is at its path from the root of the origin: `assets/game.wasm` at
  `/game.wasm`. The page that is opened is at the path of `entry`, so relative addresses work as in
  the export.
- Paths are case-sensitive, on Windows too: otherwise a game that works for its author fails
  elsewhere. A query is ignored. Anything else is a 404, directories included.
- Only `GET` and `HEAD`. `Range` is supported for files without a `Content-Encoding`, since browsers
  ask for parts of audio and video.
- Files that configure servers, such as `.htaccess`, do nothing.

`Content-Type` goes by the extension, and is `application/octet-stream` for those not known.
`.wasm` has to be `application/wasm`, or browsers cannot compile it while it downloads.

**Files that are compressed already** are sent with the encoding their last extension names, and the
type of the one before it:

| File | `Content-Encoding` | `Content-Type` |
|---|---|---|
| `game.wasm.br` | `br` | `application/wasm` |
| `game.framework.js.gz` | `gzip` | `text/javascript` |
| `game.data.unityweb` | None | `application/octet-stream` |

Unity compresses release builds with gzip by default and needs these headers. With its
"Decompression Fallback" it names files `.unityweb` and unpacks them itself, which works without.
itch.io does much the same, so exports made for it should fit.

### An origin of its own

Each game has an origin that no other game, and no page of ours, ever has. Saves are in the
browser's storage (IndexedDB, `localStorage`), which belongs to the origin, so this decides both that a
game finds its saves again and that others cannot read them.

- **The same game has the same origin** each time, in every version of it, or an update would lose
  the saves.
- **It is a secure context**: HTTPS, or an address of this machine that browsers treat so.

Which games are the same is up to [the identity](#identity).

### Threads

With `cross-origin-isolated = true` every response has:

```text
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Embedder-Policy: require-corp
```

Browsers only give a page shared memory, and so threads in wasm, with these. They are not always
sent, because the page then cannot load what other sites do not explicitly allow. Godot has made
exports without threads by default since 4.3, so most games need nothing here.

### Network

With `network = false`, a `Content-Security-Policy` keeps the page to its own origin, along with
`blob:` and `data:` addresses. Inline scripts, `eval` and compiling wasm are allowed: exports use
them, and all of the code is the game's own anyway.

With `network = true` it can also load from and connect to any site that allows it, over HTTPS and
secure WebSocket (`https:` and `wss:`).

- **What it is for**: people can be told that a game goes online before they start it, and one
  that says it does not fails when it tries.
- **What it is not**: a wall. A page can still give something away by going to another address, for
  example. It must not be shown as "this game cannot send anything".
- **Strict from the start**: allowing more later breaks no game, allowing less would.

### Not provided

- **Service workers**: the request for the script of one, which has the header `Service-Worker`, gets
  a 403. One would go on answering with the files of an old version after an update. Godot can export
  one, to work offline and to add the headers for threads: the host does both.
- **Camera, microphone, location, USB and the like**, which a page has to ask the user for: denied with `Permissions-Policy`. Fullscreen,
  capturing the pointer, gamepads and sound work as on any page. Games can get fields for the
  others when one needs them.
- **An API of ours**: a game cannot tell that it runs from an rpak. Accounts or saves kept online
  would be a later version.

## `rune run`

The front reads `[compat]` before it looks for a toolchain:

| `[compat]` | |
|---|---|
| Has `rune`, or is empty or missing | As today |
| Has `html` and not `rune` | The host of `html`, if it fits the version |
| Only others | Refused, as today |

The host is part of `rune`, not of a toolchain. It is small, no release of the runtime changes
it, and somebody who only plays such games has no use for a runtime of tens of MB.

1. Unpack the rpak to the cache, as today. A project directory is used as it is.
2. List the files in `assets` that `rune pack` would pack. Only what is in that list is ever served, so
   no address leads out of it, and case is compared exactly. The list and the manifest are read again
   when the page is reloaded, so that a new export can be tried without starting again.
3. Serve them on this machine only, and open the page in the user's browser.
4. Run until Ctrl+C.

`--web` changes nothing for such a project. `--minimal`, a toolchain (`+dev`) and arguments for the
project are refused, as none can have an effect.

**The game is the page itself**, not a frame in one of ours. Storage in frames of other sites is
restricted by browsers, and fullscreen and threads need permission from the page around them.

### The address

```text
http://<id>.localhost:<port>/index.html
```

- **`<id>`** is the first 32 hexadecimal digits of the SHA-256 of the [identity](#identity). Two
  games never share an origin, whatever their ports.
- **`<port>`** follows from the same hash, from 20000 to 29999: browsers refuse none of these, and
  systems do not give them out by themselves. The port is part of the origin, so
  it has to be the same each time, and several games can run at once.
- **If the port is taken, it fails**, and says so. `rune run --web` takes any other port then, where
  only compiled mods are missing. Here all saves would seem gone, and new ones would be lost.
- **Requests with another `Host` are refused**, as `rune-web-server` does, so that a site cannot point
  its own name here and read the game.
- **`Cross-Origin-Resource-Policy: same-origin`** on every response, so that other pages the user has
  open cannot embed its files.

### Identity

| Where it comes from | Identity |
|---|---|
| A registry | The registry and the project's name |
| An `.rpak` file | "file", the project's name, and [which saves](#saves-of-files) of that name |
| A project directory | "directory" and its absolute path, with links resolved |

### Saves of files

The name in a file is [only a claim](rpak-format.md#names). An rpak from anywhere can call itself
`@alice/platformer`, and must not get at the saves of the one a registry has checked. Between files of
the same name nothing can tell an update from a fake, so the user is asked, but only when the file has
changed. `rune` remembers in `~/.rune/html/saves.toml`, by the name, the hash of each file that was run and
which saves it has:

| The file | |
|---|---|
| Was run before | Has the saves it had, without a question |
| Is the first of its name | Has the first saves of that name, without a question |
| Is another than those run before | The user is asked |

```text
This is not the file of @alice/platformer that was run before. If it is an update of the same
game, continue with its saves. Otherwise it starts with saves of its own.
Continue with the saves? [y/n]
```

- **Yes** gives it the saves of the file of that name that was run last.
- **No** gives it new ones, at an address of their own. Those of the other file stay as they are.
- **There is no default**: a wrong yes gives saves away, and a wrong no makes them seem lost.
- **Without a terminal to ask in, it is not run**, and says why.
- **If what was remembered is lost**, the next file of each name gets the first saves of it again.

## `rune pack` and `rune rpak inspect`

`rune pack` packs for `html` when `rune run` would run it so, and checks that:

- `[mods]` is empty,
- `entry` is in what is packed, and is an `.html` file,
- `[runtime.html]` has only fields that are known, of the right types.

Hidden files stay [left out](../spec/rpak.md#assets), and it lists them as for other projects.

`rune rpak inspect` shows each runtime of `[compat]` and its versions, and for `html` whether the game
goes online.

The archive format does not change. Its limit of 1 GiB unpacked is above what itch.io takes, which
is 500 MB and 1,000 files.

## Trust

`rune run` trusts a Rune project as it does any program. A web export needs less trust: the browser
holds it in, as it does every page.

- **It cannot** read files of the user, start programs, or read what other games or sites stored.
- **It can** use the processor, fill the storage the browser gives it, look like something else, and,
  as said, get around `network = false`.
- **It is at an address of this machine**, but browsers do not let it read from other local servers
  unless those allow it.

Whether an export may be passed on is between its author and the makers of the engine, whose code
is in it. A registry should say so where games are published.

## In the rpak launcher and on sites

Later, since [the launcher](../../crates/rpak_launcher) and [the registry](../../crates/rpak_registry) do not run
or serve anything yet. They keep to the same contract.

**The launcher** is to show the page inside its own window, and `rune run` in a native one, both with an engine that
Rune downloads in place of the user's browser: see [An engine of our own for web exports](html-engine.md).

**A site** needs an origin for each game too:

- **Its own domain**, not one below that of the registry: `<id>.<domain for games>`. A game on a
  subdomain of the registry could set cookies for it.
- **On the [Public Suffix List](https://publicsuffix.org)**, so that browsers take each game for a site of
  its own.
- **Opened as a page**, not in a frame, for the reasons [above](#rune-run). A frame could come later
  for games without threads.
- **Files served one by one**: the blobs and index of
  [Downloading only what changed](rpak-downloads.md) have what that takes.

## In the code

| Where | What |
|---|---|
| [`rpak_site`](../../crates/rpak_site) | The contract, without a server: from a path and `[runtime.html]`, which it reads itself, to a file, a status and headers |
| [`rpak_html_server`](../../crates/rpak_html_server) | The server (`tiny_http`, as in `rune_web_server`), and [the address](#the-address) of a game |
| [`rpak_saves`](../../crates/rpak_saves) | Which game an rpak is, and [which saves](#saves-of-files) a file has |
| `rune_cli`, `html.rs` and `html_saves.rs` | Choosing the runtime, the checks when packing, opening the browser, asking about saves |

The contract is a crate of its own so that `rune`, the launcher and a registry on Workers cannot come to
differ. It has no dependencies that a Worker cannot have.

## Why not

- **A runtime for each engine** (`godot`, `unity`): it could share the engine between games, and run
  them natively. But each engine needs work of its own, for every version of it, and Unity's
  player is not ours to pass on. `html` does not stand in the way of a `godot` later.
- **A mod that runs such games** inside Rune: mods can only reach Bevy's entities and components. It
  would also mean writing the other engine again.
- **Another file format**, such as the zip itch.io takes: it has no name, version or runtime in it, so
  registries and the launcher would have two kinds of package.
- **A frame with `sandbox` and without `allow-same-origin`**, which needs no origin for each game: the page
  is then of no origin at all, and browsers can refuse it storage. Games could not save.
- **One origin and a path for each game**: they could read and overwrite each other's saves.
- **`blob:` addresses** made by a page of ours: relative addresses do not work from them, so every
  export would have to be rewritten.
- **A service worker** that unpacks the rpak in the browser: it needs an origin for each game all the
  same, and a server that has one can as well serve the files.

## Steps

1. Done: `rpak_site`, and `rune run` for a project directory.
2. Done: `rune pack`, and running the rpak, with [the question about saves](#saves-of-files).
3. Done: [a page in the book](../../book/src/games-of-other-engines.md) for authors: export to `assets`,
   write `rune.toml`, pack.
4. [An engine of our own](html-engine.md), for `rune run` and the launcher, which is designed.
5. The registry, with a design of its own.

Nothing should be published with `html = "1"` before [the rest is tried](#to-be-tried): until then the
contract can still change.

### What was tried

In December 2026, with `rune run` on Linux and Chromium without a window:

| | |
|---|---|
| Godot 4.4.1, with and without threads | Starts, with threads only with `cross-origin-isolated` |
| The same as a progressive web app | Starts too. That its service worker is refused is only an error in the console |
| GDevelop 5.7.290, its example "Platformer" | Starts |
| `user://` of Godot, and the storage of GDevelop | Kept after `rune` and the browser were started again |
| Rpaks of Godot's | Keep the saves in an update if told to, and otherwise start with their own |
| `<id>.localhost` | Leads to this machine, and is a secure context |
| wasm compressed with gzip and Brotli, as Unity does | Compiled while it downloads |
| Going to another place in a long sound, and workers from `blob:` | Work |
| Connecting to another site with `network = false` | Refused |

GDevelop's was exported with its own library, through `gdcore-tools`, and not with its editor.

### To be tried

| | If not |
|---|---|
| `<id>.localhost` in Firefox and Safari, also as a secure context. macOS before 26 [may not find such names](https://bugs.webkit.org/show_bug.cgi?id=160504) | `127.0.0.1` with only the port to tell games apart |
| Brotli over HTTP in Firefox and Safari, which may only take it over HTTPS | Unpack it before sending |
| Exports of Unity, with gzip, Brotli and the fallback, and whether `PlayerPrefs` are kept | |
| `rune run` on Windows and macOS | |
| Games with `network = true` | Allow what they need |

Known already: projects in C# cannot be exported for the web with Godot 4.

## Open questions

- **Removing a game's saves**, and **knowing when a game is closed**: `rune run` cannot, as the browser is the
  user's. With [an engine of our own](html-engine.md) it can do both.
- **`network` by site**: a list of sites in place of `true` tells people more, but authors have to know
  what the engine and its extensions connect to.

## Sources

- Godot: [Exporting for the Web](https://docs.godotengine.org/en/stable/tutorials/export/exporting_for_web.html)
- Unity: [Deploy a Web application](https://docs.unity3d.com/Manual/webgl-deploying.html)
- GDevelop: [HTML5 game in a local folder](https://wiki.gdevelop.io/gdevelop5/publishing/html5_game_in_a_local_folder/)
  (only a summary of it was read)
- itch.io: [Uploading HTML5 games](https://itch.io/docs/creators/html5)
- MDN: [`<iframe>`](https://developer.mozilla.org/en-US/docs/Web/HTML/Reference/Elements/iframe)
