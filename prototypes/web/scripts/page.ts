// What `index.html` leaves for the scripts here. Only types: nothing runs it.

import type { run } from "../crates/rune_web_server/www/rune-web.js";

declare global {
  interface Window {
    /** Set once the rpak has started. */
    prepared?: Awaited<ReturnType<typeof run>> & { seconds: string };
  }
}
