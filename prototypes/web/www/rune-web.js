// Runs an rpak in this page: what `rune run <file>.rpak` is natively.
//
//   import { run } from "./rune-web.js";
//   await run(fileOrUrl, { canvas: "#game" });
//
// `backend` is what runs the mods: "jco", the browser's own wasm engine, or "pulley", an
// interpreter in the runtime.
//
// The rpak is trusted, as by `rune run`. A page that runs those of others has to isolate them.

/**
 * Checks the rpak, keeps it and its compiled mods in the page's private file system (OPFS), and
 * returns what `start` needs.
 *
 * @param {Blob | string | URL} rpak
 * @param {{ backend?: "jco" | "pulley" }} [options]
 * @returns {Promise<{ name: string, backend: string, assets: [string, File][], mods: [string, File][],
 *   cached: { files: boolean, mods: number } }>}
 */
export async function prepare(rpak, { backend = "jco" } = {}) {
  if (!(rpak instanceof Blob)) {
    const response = await fetch(rpak);
    if (!response.ok) throw new Error(`${rpak}: ${response.status} ${response.statusText}`);
    rpak = await response.blob();
  }
  const worker = new Worker(new URL("worker.js", import.meta.url), { type: "module" });
  try {
    return await new Promise((resolve, reject) => {
      worker.onmessage = ({ data }) =>
        data.error === undefined ? resolve(data.prepared) : reject(new Error(data.error));
      worker.onerror = (e) => reject(new Error(e.message || "the worker did not start"));
      worker.postMessage({ rpak, backend });
    });
  } finally {
    worker.terminate();
  }
}

/** Starts a prepared project in the canvas `canvas` matches. A page can start one only. */
export async function start(prepared, { canvas }) {
  const runtime = await import(`./pkg/runtime_${prepared.backend}.js`);
  await runtime.default();
  runtime.start(canvas, prepared.assets, prepared.mods);
  return runtime;
}

export async function run(rpak, options) {
  const prepared = await prepare(rpak, options);
  const runtime = await start(prepared, options);
  return { ...prepared, runtime };
}
