// What the page and `worker.ts` send each other. Only types: nothing is built of it.

import type { Build } from "./pkg/build.js";

/** To the worker. */
export interface Request {
  build: Build;
  rpak: Blob;
  development: boolean;
}

/** From the worker, once. */
export type Response = { prepared: Prepared } | { error: string };

/** What the runtime needs to start an rpak. */
export interface Prepared {
  name: string;
  /** By their path in the assets directory. */
  assets: [path: string, file: File][];
  /** Compiled, in the order they are loaded. */
  mods: [name: string, file: File][];
  /** What was there from an earlier run: the files of the rpak, and how many compiled mods. */
  cached: { files: boolean; mods: number };
}
