// What the page and `worker.ts` send each other. Only types: nothing is built of it.

import type { Build } from "./pkg/build.js";
import type { Prepared } from "./prepared.js";

/** To the worker. */
export interface Request {
  build: Build;
  rpak: Blob;
  development: boolean;
}

/** From the worker, once. */
export type Response = { prepared: Prepared } | { error: string };
