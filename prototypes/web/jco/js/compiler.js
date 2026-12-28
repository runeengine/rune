// Compiles mods for the jco backend: to JavaScript, and core wasm that the browser compiles.
//
// Apart from the runtime because it is large and only needed the first time a mod is run.

import { $init, generate } from "@bytecodealliance/jco-transpile/component";

/** The version of the interface the runtime implements. */
const ECS = "0.0.11";

/** Compiles the component `wasm` to one file, for `load` in host.js. */
export async function compile(wasm) {
  await $init;
  const { files } = generate(wasm, {
    name: "mod",
    instantiation: { tag: "sync" },
    noTypescript: true,
    noNodejsCompat: true,
  });
  check(new TextDecoder().decode(files.find(([name]) => name === "mod.js")[1]));
  return pack(files);
}

/** jco drops the versions of what a component imports, except from the names of functions. */
function check(js) {
  for (const [, version] of js.matchAll(/"wasvy:ecs\/app@([^"#]*)#/g)) {
    if (version !== ECS) throw new Error(`it needs wasvy:ecs ${version}, not ${ECS}`);
  }
}

/** The length of the index (u32, little endian), the index as JSON, then the files. */
function pack(files) {
  const index = new TextEncoder().encode(
    JSON.stringify(files.map(([name, data]) => [name, data.length])),
  );
  const parts = [index, ...files.map(([, data]) => data)];
  const packed = new Uint8Array(4 + parts.reduce((sum, part) => sum + part.length, 0));
  new DataView(packed.buffer).setUint32(0, index.length, true);
  let at = 4;
  for (const part of parts) {
    packed.set(part, at);
    at += part.length;
  }
  return packed;
}
