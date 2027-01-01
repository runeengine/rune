# Serving the index through a Worker, and the book from this repository

Status: the index is done, up to [step 2](#order-of-work); the book has not moved. What is said of
Cloudflare and GitHub is from [their documentation](#sources), read in December 2026, and from [what
was tried](#what-was-tried). Once the book has moved, what lasts of this goes to
[releasing](releasing.md), and this file is deleted.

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

Releasing ends by pushing the signed index to the branch `dist-index`, and a Worker reads it from
there. This is now described with the rest of the domain, in [Serving the
index](releasing.md#serving-the-index), and the Worker is in
[`workers/dist-index`](../../workers/dist-index/README.md).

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

1. **Try the Worker** on `workers.dev`, without its routes and reading `gh-pages`. Done: see [what was
   tried](#what-was-tried).
2. **Pull request, the index**: `workers/dist-index`, the new branch name in `release.yml`,
   `yank.yml` and the `pre-push` hook, the design notes. Right before merging it, with no release
   or yank running:
   - add `dist-index` to the names the branch ruleset allows, and push the branch, made from
     `gh-pages` without its `.nojekyll`;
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

## What was tried

On `workers.dev`, on 1 January 2027, from one place, with a source that could be made to fail without
deploying again:

- Both files were those of the branch.
- A second request within a minute did not run the Worker (`Cf-Cache-Status: HIT`).
- Once the minute was over and the source failed, the last index was given (`STALE`). With nothing
  kept, the answer was 502.
- Once the minute was over and the source answered, the index was fetched again (`EXPIRED`).

Left to see once it is in use:

- How often GitHub limits the Worker: its logs say what GitHub answered (step 3).
- That the Redirect Rules of the domain go on working next to the routes (step 2).

## Sources

- Cloudflare: [Workers Cache](https://developers.cloudflare.com/workers/cache/),
  [its configuration](https://developers.cloudflare.com/workers/cache/configuration/),
  [routes](https://developers.cloudflare.com/workers/configuration/routing/routes/),
  [limits](https://developers.cloudflare.com/workers/platform/limits/)
- GitHub: [publishing source](https://docs.github.com/en/pages/getting-started-with-github-pages/configuring-a-publishing-source-for-your-github-pages-site),
  [custom domains](https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/managing-a-custom-domain-for-your-github-pages-site),
  [troubleshooting them](https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/troubleshooting-custom-domains-and-github-pages)
