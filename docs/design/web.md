# Running an rpak in a browser (prototype)

What `rune run <file>.rpak` is natively, in a web page: it takes one rpak and runs it. It
tests whether this can work at all, and is not part of Rune's releases.

Its crates are with the others, in `crates`: `rpak_web`, `rune_runtime_web`, `rune_web_server` and
`wasvy_jco_compiler`, and a part of `mod_host`, which runs mods natively too. What builds and tests them is in [`xtask`](../../crates/xtask),
behind its feature `web`, with the mods that are measured in its `mods/bench`. The demo is
[`examples/projects/hello_web`](../../examples/projects/hello_web).

It is not the rpak app: choosing, downloading and isolating the games of others is up to the
page that uses it. As with `rune run`, the rpak is trusted.

```sh
cargo xtask-web bundle  # builds it in target/web/www, which takes several minutes the first time
cargo xtask-web serve   # then open the address it prints: the demo
cargo xtask-web types   # checks the types of the TypeScript, once it is built
cargo xtask-web test    # in Chromium
cargo xtask-web bench   # the same: measures mods
```

## On a site

`rune-web-server export`, which the build puts in `target/debug/web` of the repository, writes the
page to a directory for a site to serve:

```sh
rune-web-server export path/to/site --rpak game.rpak
```

The page runs that rpak, or without `--rpak` asks for one. To run rpaks in a page of your own, take
`rune-web.js` and `pkg` of it, and for TypeScript `rune-web.d.ts`, which has the types:

```js
import { run } from "./rune-web.js";
await run(fileOrUrl, { canvas: "#game" });
```

A site has to be served with HTTPS: browsers have no private file system for pages without it, other
than those of `localhost`.

`cargo xtask-web bundle --dist` builds what a site should serve: smaller, but it takes minutes
longer. It also puts each file in `pkg` there compressed with brotli, as `<file>.br`. A site has
to send that with `Content-Encoding: br` and the `Content-Type` of the file itself
(`application/wasm`), as `cargo xtask-web serve` does.

What is built is kept by browsers, so that it is downloaded once. `rpak-<hash>`, `compiler-<hash>`
and `runtime-<hash>` in `pkg` are named by their contents: a site sends what is in them with
`Cache-Control: public, max-age=31536000, immutable`, and the rest (`index.html`, `rune-web.js` and
`pkg/build.js`, which says what the others are called) with `no-cache`. Browsers do not keep files
that are too large for the space they have: Chromium keeps the runtime compressed, but the 33 MB of
a build without `--dist` only in a profile on disk, not in one in memory. Keep the directories of
the build before when putting up a new one: pages that are open still ask for them. Exporting to
the same directory again does.

## Building

Building takes only Rust, with rustup: `bundle` makes JavaScript of the TypeScript by leaving
out the types, with `oxc`, which jco is made of too. It does not check them.

The crates for browsers are empty on other targets, so that builds and tests of the whole workspace
do not take what they depend on. They are built with a profile of their own, `wasm`, or `wasm-dist`
with `--dist`.

`test` and `bench` use Chrome, Chromium or Edge, over the Chrome DevTools Protocol: the one the
environment variable `CHROME` names, or else what is installed. `types` takes the compiler of
TypeScript, 7 or later: the one `cargo xtask setup` installs in `.tools` of the repository
(`cargo xtask install-tsc` does only that), or else a `tsc` in `PATH`. It checks calls to Rust as
well, by the types wasm-bindgen writes to `target/web/types`, and the types that sites get. CI
builds, checks and tests the prototype too (`.github/workflows/web.yml`), but without `--dist`.

## Running a project

`rune run --web` runs a project directory, or an rpak, in a browser. It takes a toolchain that has the web
runtime, which the build puts in `target/debug/web`, next to a local build of `rune-rt`. From the
root of the repository:

```sh
cargo build -p runeengine_runtime --features dev
cargo xtask-web bundle
cargo run -p runeengine_cli -- toolchain link dev target/debug
cargo run -p runeengine_cli -- +dev run --web path/to/project
```

`rune` picks the toolchain and resolves the mods as for a window, then starts
`web/rune-web-server` (`runeengine_web_server`) of the toolchain in place of `rune-rt`, by the same
contract. That packs the project as an rpak, serves it with the page at `http://127.0.0.1:7863`, on
this machine only, and opens it.

- Reloading the page packs the project again, so it shows changed assets and rebuilt mods. Mods
  added to `rune.toml` need `rune run --web` again.
- Assets that `rune pack` leaves out (`.rpakignore`, hidden files) are missing here too.
- It runs until Ctrl+C, whether or not a page is open.
- When the port is taken it uses any other, where the browser has no compiled mods kept.
- `RUNE_WEB_OPEN=0` leaves opening the page to you.
- Arguments for the project (`-- ARGS...`) and `--minimal` are refused. `--debug` does nothing.

## How it works

| Native | Here |
|---|---|
| `rune`, the front | `crates/rune_web_server/www/rune-web.ts`, and `crates/rpak_web/ts/worker.ts` with `runeengine_rpak_web` (reads and checks the rpak) and `wasvy_jco_compiler` |
| `~/.rune` | The origin private file system (OPFS) of the page: `rune/rpaks`, `rune/compiled` |
| `rune-rt` | `runeengine_runtime_web`: the `rune` library, as natively, built for `wasm32-unknown-unknown` |
| wasmtime compiling mods to machine code | jco compiling mods to JavaScript and core wasm, which the browser's own engine runs |

1. The worker checks the rpak, with the `rpak` crate, and that the project and its mods work with
   this version of Rune. It makes JSON of the configs for the mods and of the scenes, but does not check them by their
   schemas: `rune run --web` and `rune pack` do that before.
2. It writes the rpak's files to OPFS, and compiles each mod there, by its content hash. Both are
   kept: the next run needs neither the compiler nor to unpack.
3. The runtime gets the assets and compiled mods as `File`s and reads each when it is needed. It
   does not know of OPFS, so that it can also run where that is out of reach, such as in a
   sandboxed frame.

The runtime trusts compiled mods as it does its own code. They are never taken from an rpak,
only from the compiler here. They are JavaScript, run as a module from a `blob:` URL, which
a content security policy has to allow.

[jco](https://github.com/bytecodealliance/jco) needs a host for the interface of wasvy: the
`mod_host` crate, with its `ts/host.ts`. Natively the same crate runs mods with wasmtime, in place of
`wasvy_wasm`. What mods do to the world is the same code for both; only how a mod is loaded and called, and how it
gets its handles and WASI, is written twice. It is written against the public API of `wasvy_runtime`, so that no
crate has to be patched.

`wasvy_jco_compiler` is `js-component-bindgen`, the Rust crate jco is made of, built for the browser.
With the options it sets, it compiles mods to the same bytes as jco's npm package. It is a wasm file
of its own, `compiler-<hash>` in `pkg`, that is only fetched when there is a mod to compile.

`crates/mod_host/ts/wasi.ts` is the WASI (preview 2) mods import, mostly for their standard library. As
natively, mods have no arguments, environment variables, files or network: `std::net` returns errors.
Unlike natively, their input is empty. What a mod prints goes to the
console, a line at a time. `std::thread::sleep` stops the whole page, as it stops the game
natively.

## What it showed

Measured on one Linux machine, in Chromium, with the picture drawn in software.

- A mod runs in a browser and moves what Bevy draws, with WebGL 2.
- Sizes, with `--dist` and brotli: runtime 3.8 MB (22.8 MB unpacked), compiler 1.3 MB (only
  fetched to compile a mod), `runeengine_rpak_web` 0.1 MB. Without `--dist`, gzipped, the runtime is
  7.3 MB (33.4 MB).
- What made it smaller is LTO of all crates. `wasm-opt` did not help: on the runtime built without
  `--dist`, `-Os` and `-Oz` took minutes, and what they wrote was no smaller once compressed.
- Starting the demo, served from the same machine: 0.8 s the first time, 0.4 s from OPFS.

**Why jco.** The other way tried was wasmtime's interpreter, Pulley, inside the runtime. It needed
patched copies of wasmtime and wasvy_wasm, and was slower once a mod did any work (commit 5ff5ec6
has it). Per frame, from `cargo xtask-web bench`:

| | jco | Pulley |
|---|---|---|
| A system that does nothing | 0.5 ms | 0.2 ms |
| A system that changes 200 `Transform`s | 2.4 ms | 18 ms |
| A system with 1 million steps of integer math and memory access | 6.3 ms | 37 ms |

Part of the difference with 200 entities is not the engine: wasvy_wasm, which Pulley was measured with, starts
the query over for each result, which `mod_host` does not.

**An instance for each run of a system** is what most of the 0.5 ms is for. Natively it is cheap,
and mods have to work alike. With many small
systems it would add up: keeping the instance took a run from 0.36 ms to 0.07 ms in a test outside
Bevy. But a mod could then keep state between runs, which it cannot natively.

What `mod_host` does not do, natively either: methods that a host adds to wasvy's interface are not supported, only
the interface itself.

Not tried: browsers other than Chromium, a real GPU, input, sound, large projects, and calling
methods of components (`invoke`).
