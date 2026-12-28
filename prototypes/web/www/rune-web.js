// Runs an rpak in this page: what `rune run <file>.rpak` is natively.
//
//   import { run } from "./rune-web.js";
//   await run(fileOrUrl, { canvas: "#game" });
//
// The rpak is trusted, as by `rune run`. A page that runs those of others has to isolate them.

import build from "./pkg/build.js";

/**
 * Checks the rpak, keeps it and its compiled mods in the page's private file system (OPFS), and
 * returns what `start` needs.
 *
 * @param {Blob | string | URL} rpak
 * @param {{ development?: boolean }} [options] `development` is for `rune run --web`, which has
 *   already picked the version of Rune: it is not checked again, and what was kept of the project
 *   before it changed is removed.
 * @returns {Promise<{ name: string, assets: [string, File][], mods: [string, File][],
 *   cached: { files: boolean, mods: number } }>}
 */
export async function prepare(rpak, { development = false } = {}) {
  if (!(rpak instanceof Blob)) {
    const response = await fetch(rpak);
    if (!response.ok) {
      const reason = (await response.text()) || response.statusText;
      throw new Error(`${rpak}: ${response.status} ${reason}`);
    }
    rpak = await response.blob();
  }
  const worker = new Worker(new URL(`pkg/${build.front}/worker.js`, import.meta.url), { type: "module" });
  try {
    return await new Promise((resolve, reject) => {
      worker.onmessage = ({ data }) =>
        data.error === undefined ? resolve(data.prepared) : reject(new Error(data.error));
      worker.onerror = (e) => reject(new Error(e.message || "the worker did not start"));
      worker.postMessage({ build, rpak, development });
    });
  } finally {
    worker.terminate();
  }
}

/** Starts a prepared project in the canvas `canvas` matches. A page can start one only. */
export async function start(prepared, { canvas }) {
  const runtime = await import(`./pkg/${build.runtime}/runtime.js`);
  await runtime.default();
  runtime.start(canvas, prepared.assets, prepared.mods);
  return runtime;
}

export async function run(rpak, options) {
  const prepared = await prepare(rpak, options);
  const runtime = await start(prepared, options);
  return { ...prepared, runtime };
}
