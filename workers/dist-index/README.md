# dist-index

The [Cloudflare Worker](https://developers.cloudflare.com/workers/) that serves the signed index of
runtimes at <https://dist.runeengine.org/runtime/index.json>, with its signature, `index.json.sig`.
It reads them from the branch `dist-index` of this repository. Why it is there:
[The domain](../../docs/design/releasing.md#the-domain).

Releasing does not deploy it: it always gives what the branch holds.

## Deploying

By hand, with Node.js and an API token of the account in `wrangler.toml` that may edit Workers
scripts, and Workers routes of the zone `runeengine.org`. In this directory:

```sh
CLOUDFLARE_API_TOKEN=... npx wrangler deploy
```

The cache of a new version starts empty: until it has the index, a failure of GitHub reaches fronts.
Then check both addresses:

```sh
for file in index.json index.json.sig; do
  curl -fsS "https://dist.runeengine.org/runtime/$file" | sha256sum
  curl -fsS "https://raw.githubusercontent.com/runeengine/rune/dist-index/runtime/$file" | sha256sum
done
```

`npx wrangler dev` runs the Worker on this machine, but does not imitate its cache.
