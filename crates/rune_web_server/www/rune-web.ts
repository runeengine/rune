// Runs an rpak in this page: what `rune run <file>.rpak` is natively.
//
//   import { run } from "./rune-web.js";
//   await run(fileOrUrl, { canvas: "#game" });
//
// The rpak is trusted, as by `rune run`. A page that runs those of others has to isolate them.

// First, so that what is built keeps the comment above.
import build from "./pkg/build.js";
// These two by where a site has their types.
import type { Prepared } from "./pkg/prepared.js";
import type * as Runtime from "./pkg/runtime.js";
import type { Request, Response as Answer } from "../../rpak_web/ts/messages.js";

export type { Prepared };

export interface PrepareOptions {
  /**
   * For `rune run --web`, which has already picked the version of Rune: it is not checked again,
   * and what was kept of the project before it changed is removed.
   */
  development?: boolean;
}

export interface StartOptions {
  /** A CSS selector of the canvas to draw in. */
  canvas: string;
}

/**
 * Checks the rpak, keeps it and its compiled mods in the page's private file system (OPFS), and
 * returns what `start` needs.
 */
export async function prepare(
  rpak: Blob | string | URL,
  { development = false }: PrepareOptions = {},
): Promise<Prepared> {
  if (!(rpak instanceof Blob)) {
    const response = await fetch(rpak);
    if (!response.ok) {
      const reason = (await response.text()) || response.statusText;
      throw new Error(`${rpak}: ${response.status} ${reason}`);
    }
    rpak = await response.blob();
  }
  const worker = new Worker(new URL(`pkg/${build.rpak}/worker.js`, import.meta.url), { type: "module" });
  try {
    return await new Promise<Prepared>((resolve, reject) => {
      worker.onmessage = ({ data }: MessageEvent<Answer>) =>
        "error" in data ? reject(new Error(data.error)) : resolve(data.prepared);
      worker.onerror = (e) => reject(new Error(e.message || "the worker did not start"));
      const request: Request = { build, rpak, development };
      worker.postMessage(request);
    });
  } finally {
    worker.terminate();
  }
}

/** Starts a prepared project in the canvas `canvas` matches. A page can start one only. */
export async function start(
  prepared: Prepared,
  { canvas }: StartOptions,
): Promise<typeof Runtime> {
  const runtime: typeof Runtime = await import(`./pkg/${build.runtime}/runtime.js`);
  await runtime.default();
  runtime.start(canvas, prepared.assets, prepared.mods, prepared.configs, prepared.scenes);
  return runtime;
}

/** Prepares an rpak and starts it. */
export async function run(
  rpak: Blob | string | URL,
  options: PrepareOptions & StartOptions,
): Promise<Prepared & { runtime: typeof Runtime }> {
  const prepared = await prepare(rpak, options);
  const runtime = await start(prepared, options);
  return { ...prepared, runtime };
}
