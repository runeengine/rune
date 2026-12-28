# Running an rpak in a browser (prototype)

What `rune run <file>.rpak` is to be natively, in a web page: it takes one rpak and runs it. It
tests whether this can work at all, and is not part of Rune's workspace, releases or CI.

It is not the rpak app: choosing, downloading and isolating the games of others is up to the
page that uses it. As with `rune run`, the rpak is trusted.

```sh
./build.sh           # the first build takes several minutes
node serve.mjs       # then open the address it prints
node test.mjs        # in Chromium, with Playwright
node bench.mjs       # the same: compares the backends
```

```js
import { run } from "./rune-web.js";
await run(fileOrUrl, { canvas: "#game" }); // or with `backend: "pulley"`
```

Two backends can run the mods, each with a runtime of its own:

- **jco** (the default): [jco](https://github.com/bytecodealliance/jco) turns a mod into JavaScript
  and core wasm, which the browser's own engine runs. `jco` has the rest: what `wasvy_wasm` is
  natively, written against the public API of `wasvy_runtime`.
- **pulley**: wasmtime turns a mod into bytecode, which its interpreter in the runtime runs.

## How it works

| Native | Here |
|---|---|
| `rune`, the front | `www/rune-web.js`, and `www/worker.js` with `front` (reads and checks the rpak) and a compiler: `jco/js/compiler.js` or `compiler` |
| `~/.rune` | The origin private file system (OPFS) of the page: `rune/rpaks`, `rune/compiled` |
| `rune-rt` | `runtime`: Bevy and wasvy, built for `wasm32-unknown-unknown` |
| wasmtime compiling mods to machine code | One of the backends |

1. The worker checks the rpak, with the `rpak` crate, and that the project and its mods work with
   this version of Rune.
2. It writes the rpak's files to OPFS, and compiles each mod there, by its content hash. Both are
   kept: the next run needs neither the compiler nor to unpack.
3. The runtime gets the assets and compiled mods as `File`s and reads each when it is needed. It
   does not know of OPFS, so that it can also run where that is out of reach, such as in a
   sandboxed frame.

The runtime trusts compiled mods as it does its own code. They are never taken from an rpak,
only from the compiler here. With jco that is JavaScript, run as a module from a `blob:` URL, which
a content security policy has to allow.

## Patches

Only pulley needs them. `build.sh` downloads two crates, checks them and applies `patches`:

- **wasmtime**: with `std`, it does not build for a host without virtual memory. Three errors, all
  about mapping files.
- **wasvy_wasm**: takes the engine's settings, loads precompiled mods on wasm32, and has a small
  WASI of its own there (`src/wasi_web.rs`), since `wasmtime-wasi` does not build. What it lacks,
  such as files and sockets, traps when a mod calls it.

Without them gone upstream, or kept as forks, pulley cannot leave the prototype.

## What it showed

Measured on one Linux machine, in Chromium, with the picture drawn in software.

- A mod runs in a browser and moves what Bevy draws, with WebGL 2, with either backend.
- jco is the better one: it needs no patches, and is faster once a mod does any work.

| | jco | pulley |
|---|---|---|
| Runtime, gzipped | 7.3 MB | 7.5 MB |
| Compiler, gzipped (only fetched to compile) | 2.2 MB | 1.5 MB |
| First start of the demo, served locally | 0.8 s | 1.1 s |
| Later starts, from OPFS | 0.4 s | 0.4 s |
| A system that does nothing | 0.5 ms | 0.2 ms |
| A system that changes 200 `Transform`s | 2.4 ms | 18 ms |
| A system with 1 million steps of integer math and memory access | 6.3 ms | 37 ms |

The last three are per frame, from `bench.mjs`. Part of the difference with 200 entities is not the
engine: wasvy starts the query over for each result, which `jco` does not.

**An instance for each run of a system** is what most of the 0.5 ms is for. wasvy does so natively,
where it is cheap, and `jco` does the same, so that mods work alike. With many small systems it
would add up: keeping the instance took a run from 0.36 ms to 0.07 ms in a test outside Bevy. But a
mod could then keep state between runs, which it cannot natively.

What jco does not do:

- It fails on names with capitals, such as `my-HTTP-system`.
- Methods that a host adds to wasvy's interface are not supported, only the interface itself.

Not tried: browsers other than Chromium, a real GPU, input, sound, large projects, and calling
methods of components (`invoke`).
