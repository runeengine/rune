# Running an rpak in a browser (prototype)

What `rune run <file>.rpak` is to be natively, in a web page: it takes one rpak and runs it. It
tests whether this can work at all, and is not part of Rune's workspace, releases or CI.

It is not the rpak app: choosing, downloading and isolating the games of others is up to the
page that uses it. As with `rune run`, the rpak is trusted.

```sh
./build.sh           # the first build takes several minutes
node serve.mjs       # then open the address it prints
node test.mjs        # in Chromium, with Playwright
```

```js
import { run } from "./rune-web.js";
await run(fileOrUrl, { canvas: "#game" });
```

## How it works

| Native | Here |
|---|---|
| `rune`, the front | `www/rune-web.js`, and `www/worker.js` with `front` (reads and checks the rpak) and `compiler` |
| `~/.rune` | The origin private file system (OPFS) of the page: `rune/rpaks`, `rune/compiled` |
| `rune-rt` | `runtime`: Bevy and wasvy, built for `wasm32-unknown-unknown` |
| wasmtime compiling mods to machine code | wasmtime compiling mods to bytecode, and its Pulley interpreter |

1. The worker checks the rpak, with the `rpak` crate, and that the project and its mods work with
   this version of Rune.
2. It writes the rpak's files to OPFS, and compiles each mod there, by its content hash. Both are
   kept: the next run needs neither the compiler nor to unpack.
3. The runtime gets the assets and compiled mods as `File`s and reads each when it is needed. It
   does not know of OPFS, so that it can also run where that is out of reach, such as in a
   sandboxed frame.

The runtime trusts compiled mods as it does its own code. They are never taken from an rpak,
only from the compiler here.

## Patches

`build.sh` downloads two crates, checks them and applies `patches`:

- **wasmtime**: with `std`, it does not build for a host without virtual memory. Three errors, all
  about mapping files.
- **wasvy_wasm**: takes the engine's settings, loads precompiled mods on wasm32, and has a small
  WASI of its own there (`src/wasi_web.rs`), since `wasmtime-wasi` does not build. What it lacks,
  such as files and sockets, traps when a mod calls it.

Without them gone upstream, or kept as forks, this cannot leave the prototype.

## What it showed

Measured on one Linux machine, in Chromium and Node.js; the picture was drawn in software.

- A mod runs in a browser and moves what Bevy draws, with WebGL 2.
- Sizes, gzipped: runtime 7.5 MB (34 MB unpacked), compiler 1.5 MB, front 0.2 MB.
- Starting `demo`, served from the same machine: 1.2 s the first time, 0.5 s from OPFS.
- **Pulley is slow for heavy mods**: a loop of 10 million memory accesses took about 190 ms, and
  14 ms when [jco](https://github.com/bytecodealliance/jco) had turned the same component into
  JavaScript and core wasm, which the browser compiles.
- wasvy makes a new instance of the mod each time one of its systems runs. That took 0.02 ms with
  Pulley and 0.06 ms with jco, for a tiny component.

With that software drawing it ran at about 26 frames per second.

Not tried: browsers other than Chromium, a real GPU, input, sound, and large projects.
