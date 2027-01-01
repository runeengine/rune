// Serves the signed index of runtimes, which is on the branch dist-index, at
// https://dist.runeengine.org. Design: docs/design/releasing.md#the-domain.
const SOURCE = "https://raw.githubusercontent.com/runeengine/rune/dist-index";

export default {
  async fetch(request) {
    const source = await fetch(SOURCE + new URL(request.url).pathname);
    // Any failure, a 429 or a 404 too, as a 5xx: the cache then gives the last good answer.
    if (!source.ok) {
      console.error(`GitHub answered ${source.status}`);
      return new Response("The index cannot be reached\n", { status: 502 });
    }
    return new Response(source.body, {
      headers: { "Cache-Control": "public, max-age=60, stale-if-error=604800" },
    });
  },
};
