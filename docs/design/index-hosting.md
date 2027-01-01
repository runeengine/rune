# Serving the index through a Worker, and the book from this repository

Status: draft design. The Worker was tried on one machine, against a source made to fail; nothing
is deployed. What is said of Cloudflare and GitHub is from [their documentation](#sources), read in
December 2026; what is not in there is [listed to be tried](#to-be-tried). Once it is in use, what
lasts of this moves to [releasing](releasing.md) and [toolchains](toolchains.md), and this file is
deleted.

## Goal

The book is written here but served by GitHub Pages of another repository, `runeengine/docs`,
because a repository has one Pages site and that of this one serves the index of runtimes (see
[The book](releasing.md#the-book)). That takes a second repository, a deploy key that can write to
it, and a job that force-pushes.

Pages is made for sites such as the book; the index is two files for a program. Moving the index
away gives the Pages site of this repository to the book, and `runeengine/docs` is no longer needed.

Nothing changes for users: `docs.runeengine.org` and `dist.runeengine.org` stay, as do every
published front, the signature of the index, and mirrors.

## In short

```text
                             now                              then
index: kept in               gh-pages branch                  dist-index branch
index: served by             Pages of this repository,        a Worker on dist.runeengine.org,
                             redirected to                    which reads the branch
archives, installers         redirected to GitHub Releases    the same
book: served by              Pages of runeengine/docs         Pages of this repository
book: published with         a deploy key                     the run's own token
```

## The index

Releasing ends as it does now: the job [`index`](releasing.md#index), or `yank`, pushes the signed
index to a branch. A Worker reads it from there when it is asked for. So CI has no secret of
Cloudflare for it, no step is added that can fail after the push, and what is served is always what
the branch holds, a few minutes later at most.

### The branch

It is renamed from `gh-pages` to `dist-index`, since Pages no longer has to do with it. It holds
`runtime/index.json` and `runtime/index.json.sig`; `.nojekyll` goes. Nothing else changes in
`release.yml` and `yank.yml`.

### The Worker

`workers/dist-index`, in the Cloudflare account that has `runeengine.org`:

```js
// index.js
const SOURCE = "https://raw.githubusercontent.com/runeengine/rune/dist-index";

export default {
  async fetch(request) {
    const source = await fetch(SOURCE + new URL(request.url).pathname);
    // Any failure, a 429 or a 404 too, as a 5xx: the cache then gives the last good answer.
    if (!source.ok) return new Response("The index cannot be reached\n", { status: 502 });
    return new Response(source.body, {
      headers: { "Cache-Control": "public, max-age=60, stale-if-error=604800" },
    });
  },
};
```

```toml
# wrangler.toml
name = "dist-index"
account_id = "..."
main = "index.js"
compatibility_date = "..."
workers_dev = false
preview_urls = false
routes = [
  { pattern = "dist.runeengine.org/runtime/index.json", zone_name = "runeengine.org" },
  { pattern = "dist.runeengine.org/runtime/index.json.sig", zone_name = "runeengine.org" },
]

[cache]
enabled = true
```

- **The cache is in front of the Worker** (Workers Cache), so the Worker only runs, and GitHub is
  only asked, when what is kept is older than a minute. People behind one address no longer share
  the limit GitHub sets on it, which is why the index is not simply redirected there.
- **When GitHub fails or limits the Worker**, whose own address is shared with others at Cloudflare,
  the cache goes on giving the last index for up to a week. That is only for what it has kept: a
  place of Cloudflare's that has not got the index answers 502, and a front goes on with [the
  index it has](toolchains.md#newer-releases), if any.
- **Two routes, not a custom domain**: the Worker gets the two addresses of the index and nothing
  else, so it needs no check of what it is asked for. The other addresses of the domain keep their
  [Redirect Rules](releasing.md#the-domain), and the `AAAA` record to `100::` stays.
- **How late the index may be**: GitHub lets the files be kept for 5 minutes, and the Worker's cache
  adds one: about 6 minutes, where Pages allows 10. As now, the two files are kept apart from each
  other, so for that long after a release a front may get a new index with the old signature. It
  refuses it, and succeeds when asked again later.
- **The daily limit**: without a paid plan, an account's Workers answer 100,000 requests a day,
  cached ones included, and the registry's count too. Looking for newer releases takes two, once a
  day at most, so that is some 50,000 people a day. Beyond it, a paid plan or
  [a redirect](#going-back) helps.

### Changing the Worker

By hand, with `npx wrangler deploy`, as the [registry's](../../crates/rmod_registry_worker/README.md)
is. It has no reason to change with a release, so it is not worth a token in CI.

### What has to be trusted

As with the redirect it replaces, whoever controls the Worker or the zone can stop the index, or serve
an older one with its signature, which would hide a new version or a yank. They cannot make fronts
install anything the project did not sign.

## The book

`book.yml` publishes with GitHub's own actions instead of a push:

- **`build`** is as now, and on `main` uploads the site with `actions/upload-pages-artifact`.
- **`publish`** is `actions/deploy-pages` alone, in the environment `github-pages`, with
  `pages: write` and `id-token: write`. There is no key, and no branch with built files.
- **The domain** is a setting of the repository's Pages: with this way of publishing, GitHub ignores
  a `CNAME` file, so `cname` goes from `book.toml`.
- **DNS** does not change: `docs` is already a `CNAME` record to `runeengine.github.io`, which finds
  the repository by the domain.

This repository's Pages have [no domain of their own](releasing.md#setting-up-the-repository) today,
so that `runeengine.github.io/rune` does not redirect. With the index gone from there, that no
longer matters.

## Order of work

The index moves before the book, since the book takes its place.

1. **Try the Worker** on `workers.dev`, without its routes and reading `gh-pages`: that both files
   are those of the branch, and what is [to be tried](#to-be-tried) of the cache.
2. **Pull request, the index**: `workers/dist-index`, the new branch name in `release.yml`,
   `yank.yml` and the `pre-push` hook, the design notes. Right before merging it, with no release
   or yank running:
   - add `dist-index` to the names the branch ruleset allows, and push the branch, made from
     `gh-pages`;
   - deploy the Worker with its routes, then turn off the Redirect Rule of the index, without
     deleting it;
   - check that both addresses of the index answer 200 with the files of the branch, that an archive
     and `install.sh` still redirect, and that a front with nothing cached installs a runtime.
3. **Wait** until a release has gone through it, or a week without trouble. Until a release does,
   turning the Redirect Rule back on and removing the routes undoes everything; after one,
   `gh-pages` has to be brought up to date first.
4. **Pull request, the book**: `book.yml`, `book.toml`, the design notes. Before merging it, set the
   source of Pages to GitHub Actions, and the environment `github-pages` to deploy from `main`
   instead of `gh-pages`. Merging it replaces the index at `runeengine.github.io/rune` with the
   book: check it there.
5. **The domain of the book**: remove `docs.runeengine.org` from the Pages of `runeengine/docs`, and
   set it here, since two sites cannot have the same. The book may be away, or without HTTPS, until
   GitHub has made a certificate: up to an hour. Then enforce HTTPS.
6. **Clean up**: turn off Pages of `runeengine/docs` and archive the repository; delete its deploy
   key, the environment `docs`, the branch `gh-pages` and its name in the ruleset and the hook, and
   the Redirect Rule that was turned off.

`release/v0.0.2` still has a `release.yml` that pushes to `gh-pages`. It is not run again, as
[0.0.x versions have no patches](releasing.md#branches). The next release branch is made after
step 2.

### Going back

If the Worker is ever the problem, a Redirect Rule from the index to
`https://raw.githubusercontent.com/runeengine/rune/dist-index/runtime/index.json${2}`, with the routes
removed, serves the same files without it. GitHub then limits each address by itself, so it is for
an emergency, not for good.

## Instead of it

- **The Worker with a copy of the index** (static assets): answers without GitHub, without a daily
  limit, and replaces both files at once. But each release and yank has to deploy it: a Cloudflare
  token in CI, Wrangler and its packages in the release, and one more step that can fail between the
  branch and what is served.
- **The book on Cloudflare, the index left on Pages**: the smallest change for releasing, which
  stays as it is. But the site is then what needs a token and a deployment, and Pages, made for
  sites, is left to serve two files to a program.
- **Both in this repository's Pages**: every change of the book would publish the index again, and a
  mistake in one could take away the other.
- **The index on the newest GitHub release**, without a branch: releases are immutable, so a yank
  could not change it. The newest release may also be the front's, and the index would be public
  before the crates are.
- **Redirecting to `raw.githubusercontent.com`** for good: needs no Worker, but people behind one
  address share its limit.

## To be tried

`wrangler dev` does not imitate the cache, so on one machine only the Worker itself was tried: it
gives the files, and answers 502 when the source answers 429. On Cloudflare:

- That a second request within a minute does not run the Worker (`Cf-Cache-Status: HIT`).
- That once the minute is over and the source fails, the last index is given (`STALE`).
- How often GitHub limits the Worker, seen in its logs in step 3.
- That the other Redirect Rules of the domain go on working next to the routes.

## Sources

- Cloudflare: [Workers Cache](https://developers.cloudflare.com/workers/cache/),
  [its configuration](https://developers.cloudflare.com/workers/cache/configuration/),
  [routes](https://developers.cloudflare.com/workers/configuration/routing/routes/),
  [limits](https://developers.cloudflare.com/workers/platform/limits/)
- GitHub: [publishing source](https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site),
  [custom domains](https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/managing-a-custom-domain-for-your-github-pages-site),
  [troubleshooting them](https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/troubleshooting-custom-domains-and-github-pages)
