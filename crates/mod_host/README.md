# mod_host

Runs the mods of the Rune engine, which are WebAssembly components, and gives them the interface `rmod:api` (`wit`).
Mods in Rust use it through [`rune_mod`](https://github.com/runeengine/rune/tree/main/crates/rune_mod).
[`bevy_rune`](https://github.com/runeengine/rune/tree/main/crates/bevy_rune) adds the `ModHostPlugin` of this crate,
after the one of `wasvy_runtime`, which manages the mods that this loads.

What mods can do to the world is the same code everywhere. Only what runs them differs:

- **Natively**, wasmtime (`src/native.rs`).
- **In a browser**, its own engine (`src/browser.rs` and `ts`). Mods have to be compiled by
  [`wasvy_jco_compiler`](https://github.com/runeengine/rune/tree/main/crates/wasvy_jco_compiler) first, and
  `ts` has to be built to `mod_host/js` next to the JavaScript of wasm-bindgen, as `cargo xtask-web bundle`
  does. See the [web prototype](https://github.com/runeengine/rune/blob/main/docs/design/web.md).

Each run of a system gets a new instance of its mod, so a mod keeps nothing between them but what it
puts in the world. Mods can print, and tell the time. They have no arguments, environment variables, files or network.
