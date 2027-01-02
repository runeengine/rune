# Downloading only what changed of an rpak

Status: draft design, nothing of it is implemented. What a browser does today is in
[Running an rpak in a browser](web.md), and the archive format in [its specification](../spec/rpak.md).

How a page that ran one build of a game gets the next by downloading only the files that differ. It
is for the browser first, and for games in development most of all, which change many times a day.
Native fronts could use the same later.

## Problem

An rpak is one gzip-compressed tar. The page knows it by the SHA-256 of the whole archive, so when
one asset changes:

- the whole archive is downloaded again,
- it is held in memory, compressed and unpacked, up to the 1 GiB `Limits` allows, and
- every file is written to the page's private file system (OPFS) again.

Only compiled mods are kept from one build to the next, since they are stored by content hash. The
idea here is to do the same with every file.

## The index

Next to the archive there is a second form of the same package: an index that lists its files, and
the files themselves, named by their contents.

```text
my_game.json          the index: the only file that changes
blobs/<sha256>        the contents of each file, never changed once there
```

```json
{
  "format": 1,
  "blobs": "blobs/",
  "files": [
    { "path": "assets/player.glb", "size": 1843200, "sha256": "5c68...1bdd" },
    { "path": "mods/physics/physics.wasm", "size": 90112, "sha256": "09af...77e2" },
    { "path": "mods/physics/rmod.toml", "size": 214, "sha256": "e13b...c05a" },
    { "path": "rpak.lock", "size": 311, "sha256": "77d0...41f9" },
    { "path": "rpak.toml", "size": 187, "sha256": "a4c2...9e10" }
  ]
}
```

| Field | Meaning |
|---|---|
| `format` | Version of the index. A reader refuses one it does not know |
| `blobs` | Where the blobs are: an address relative to that of the index, ending in `/` |
| `files` | Every file of the package, sorted by path, as `Package::files` returns them |
| `path` | As in an archive: relative, inside the package, joined with `/` |
| `size` | Bytes, not compressed |
| `sha256` | Of the contents, not compressed, in lowercase hexadecimal |

- **The same package**: an archive and an index of it hold the same files, so either can be made
  from the other. The archive stays what is shared, published and run with `rune run`.
- **Nothing is repeated**: the name, version and Rune requirement stay in `rpak.toml`, which is a
  blob of its own. A copy in the index could say something else.
- **JSON**: only tools write and read it, and a page can without a parser of its own.
- **Blobs can be shared** by all builds, and by several games, that name the same directory.

### Identity

A build is identified by its **content hash**, made as that of a mod (`rmod::ContentHash`): the
SHA-256 of one `<sha256>  <path>` line per file, sorted by path. It follows from the index alone,
does not depend on JSON's formatting or on `blobs`, and is the same for an archive with the same
files.

The content hash of each mod follows too, from its two files and their paths in its directory. So
whether a mod is the one `rpak.lock` pins, and whether it is compiled already, is known before
downloading it.

A path must not hold a line feed, or two packages could have the same hash. Reading archives
does not refuse that yet, and has to.

### Compression

Hashes and sizes are of the plain contents. Compression is left to HTTP: a server may send a blob
with `Content-Encoding`, which the browser undoes before the page sees it.

This loses something: a static host may not compress files it knows nothing about, and blobs have no
file extension. The download of everything can then be larger than the archive. PNG, Ogg and the
like do not compress anyway; mods and uncompressed models do. See [Open
questions](#open-questions). Registries store and send blobs [compressed with
Brotli](registry-storage.md#sending-files).

## Getting a build

1. **Get the index**, with `Cache-Control: no-cache`, and check it: a known `format`, paths valid
   and distinct, and sizes that add up to no more than the limit.
2. **Compare the content hash** with the builds kept. If this one is complete, go to step 7.
3. **Get the small files first**: `rpak.toml`, `rpak.lock` and each `rmod.toml`. With the hashes in
   the index they are enough for the checks an archive gets: that the mods are those declared, fit
   each other and the lock, and that this version of Rune can run them. What cannot run fails here,
   before the large files.
4. **Record the build** as incomplete, so that what is downloaded for it is not
   [removed](#removing).
5. **Download the blobs that are missing**, a few at a time. Each is streamed to `<sha256>.partial`,
   without ever being whole in memory, and hashed on the way. It is stopped if it goes over `size`,
   and renamed to `<sha256>` only if the hash is right. For an index from a registry there are [two
   addresses](registry-storage.md#sending-files): what the first does not have (404) is asked for at the
   second. The registry gives both beside the index, which is a blob itself and cannot say it.
6. **Compile the mods** that are not compiled yet, then record the build as complete.
7. **Start** the runtime with a `File` for each asset path, taken from the blobs.

```text
index ──► files listed ──┬─ kept already ──────────────► use
                         └─ missing ──► download, check ─► keep, use
```

- **An interrupted download goes on** where it stopped, but for the files that were halfway: whole
  blobs are found the next time.
- **A renamed or copied asset** costs nothing: its contents are there already.
- **The runtime does not change**: it takes pairs of a path and a `File` today, and does not know
  how they are stored.
- **Hashing needs our own code**: the browser's `crypto.subtle.digest` takes only whole buffers.
  `sha2`, in `runeengine_rpak_web`, can hash piece by piece.
- **An archive is stored the same way**: its files are written as blobs, so an rpak opened from disk
  shares them with the builds that were downloaded.

### In the page's file system

```text
rune/blobs/<sha256>                  contents of files, of any build
rune/builds/<content hash>.json      the index, where it came from, and whether it is complete
rune/compiled/<jco>/<content hash>   compiled mods, as today
```

`rune/blobs` and `rune/builds` replace `rune/rpaks/<sha256 of the archive>/`.

Browsers may clear all of this when space runs out, and users can. A build is therefore only
complete if its blobs are there: a missing one is downloaded again. The page can ask to be kept
(`navigator.storage.persist`), and should check that there is space (`estimate`) before downloading.

### Removing

Once a build is complete, earlier ones from the same address are no longer needed. Their records are
removed then, and not before, so that their blobs could be used for the new one. Blobs that no
record names are removed later, when no page is running a game.

That has to be certain: the runtime reads assets when it needs them, so one removed under it fails
in the middle of a game. Each page holds a shared lock (Web Locks) from before it prepares a build
until it closes. Removing takes the same lock exclusively, only if it is free at once, before the
page takes its own.

### Errors

| What | Then |
|---|---|
| The index cannot be reached | Run the last complete build from that address, saying so |
| A blob is missing (404) or has the wrong contents | Get the index once more, as a new build may have replaced it; if that changes nothing, fail and name the file |
| No space left | Fail, saying how much is needed. The build before is still complete |

## Putting up a build

CI builds the mods and packs the project, as for an archive, then writes the index and blobs to
where a site is served from. No server of ours is needed.

- **Blobs first, the index last**: a page that sees the new index then finds all it names.
- **Only new blobs are uploaded**: one that is there already has the right contents.
- **Old blobs are kept for a while**, for pages that have the index before. Removing them is up to
  the site: those that no index served lately names.
- **Caching**: blobs with `public, max-age=31536000, immutable`, the index with `no-cache`.
- **Another origin** than the page's has to allow it with CORS.

`rune-web-server export` is the first place to make this: it already writes the page and an rpak for
a site.

While developing, `rune run --web` could serve an index too, with blobs straight from the project
directory. Downloading from the same machine is cheap; what it saves is packing, and writing every
asset again on each reload.

## Trust

Every blob is checked against the index, so blobs can come from anywhere. The index is trusted as
the archive is today: as much as the site it came from, over HTTPS. Signing would only have to cover
the index.

Compiled mods are still made in the browser, and never downloaded.

## Why not

### Git, in the browser

A clone with Git LFS also downloads only what changed. But Git's own protocol cannot be used from a
page: GitHub does not allow it with CORS, so it would take a proxy. The history, merging and a build
of Git for wasm are of no use to someone who only plays.

### Files straight from GitHub

Tried in December 2026 with public repositories: these can be read from any page, without a proxy.

| | For |
|---|---|
| `api.github.com/repos/<repo>/git/trees/<commit>?recursive=1` | Every path, with Git's hash of it |
| `raw.githubusercontent.com` | Files, and the pointers of those in LFS |
| `media.githubusercontent.com/media` | The contents of files in LFS |

An LFS pointer holds the SHA-256 and size of the file, which is just what an index entry needs. It
could be another source of the same blobs, but not the main one:

- **Mods are not built there**: a repository normally has their source only.
- **Private repositories** need a token in the page. `raw.githubusercontent.com` refused the
  preflight request for one; the other two allow it, but downloading with a token was not tried.
- **Limits**: the API allows few requests without signing in, and downloads from LFS count against
  the bandwidth of the repository's owner.

Repositories are still where CI gets the project from. It has none of these problems.

### Reading parts of one file

A format with a table of contents, such as zip, could be read with HTTP range requests. It would
stay one file, but the archive format would have to change, zip has no hash fit to identify
contents by, and every host would have to support ranges. Each build would also be uploaded whole.

## Steps

Each is of use without the next.

1. Store files as blobs in OPFS, still from an archive. Unchanged assets are not written again.
2. Make the index in the `rpak` crate: writing, reading, checking and the content hash. Checks that
   need only manifests and hashes have to be split from those that need the contents.
3. `rune-web-server export` writes an index and blobs, and the page runs them.
4. `rune run --web` serves an index.

## Open questions

- **Compressed blobs**, where no registry [takes care of it](registry-storage.md#encodings): whether to also store some compressed, with a field in the index saying
  how, for hosts that do not compress. Measure with a real game first.
- **Large files that change a little**: a 500 MB file is downloaded whole. Splitting files into
  chunks would help, but only where a change leaves most bytes alone, which compressed assets do
  not. An index with chunks would be a new `format`.
- **Many small files**: thousands of requests may be slow even with HTTP/2. Small files could be
  sent together the first time, or the archive be used for that.
- **Starting before everything is there**: the runtime could ask for assets as it needs them. It
  would need to wait for downloads, and games to show that they do.
- **The rpak registry**: that it stores and serves an index and blobs, so that updates of published games are
  small too, is designed in [Storing each file once](registry-storage.md).
- **Mods that are left out**: [rpaks are to leave out](rpak-mods.md) the mods that a registry has. An index then does not
  list them, and a build is identified by the project hash described there.
- **The size limit**: 1 GiB protects the memory of whoever unpacks an archive. Without holding files
  in memory, an index could allow more.
