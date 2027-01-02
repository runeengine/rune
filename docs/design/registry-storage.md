# Storing each file once

Status: draft design, nothing of it is implemented. Today the rmod registry stores each archive whole, and the
rpak registry stores nothing yet. Limits and prices are from Cloudflare's [documentation](#sources), read
in January 2027.

How the registries for mods and rpaks can store the files in packages instead of archives, each only once, in one
R2 bucket, and remove those that nothing needs any more.

## Problem

Archives are stored under their SHA-256 (`blob_key` in [`rmod_registry`](../../crates/rmod_registry/src/api.rs)), so
only identical ones are shared. When one asset of a game changes, its whole archive is stored again. As versions are
never deleted, this adds up.

A game of 200 MB with 50 versions, each changing 5% of it, in files of their own:

| | Stored | For 1,000 such games, at $0.0185 per GB and month |
|---|---|---|
| Archives | 10 GB | about $185 a month |
| Each file once | 0.69 GB | about $13 a month |

**Mods gain little by themselves**: nearly all of one is a single component, which differs in every version. They
are stored the same way because rpaks [name them](rpak-mods.md), and a bundled one is made of their files.

## Blobs

Every file is a **blob**, called by the SHA-256 of its plain contents: `blobs/<sha256>`. So are the two kinds of lists
that say which files belong together:

| | Is | Called by |
|---|---|---|
| File | The contents of one file of a package | Its SHA-256 |
| Listing of a mod | The lines `<sha256>  <path>` of [its content hash](../spec/rmod.md#the-content-hash) | The content hash, which is the SHA-256 of just that |
| Index of an rpak | The JSON of [Downloading only what changed](rpak-downloads.md#the-index) | Its SHA-256, which the version's record has |

So the content hash in an `rpak.lock` leads to every file of a mod, without asking a database:

```text
index of an rpak ─┬─► its own files
                  └─► rpak.lock ──► content hash ──► listing of the mod ──► its files
```

An index lists what is in the rpak, so mods that were left out are not in it. Both forms are the same blobs: a bundled
rpak only adds the files of the mods.

### Compressed once

A blob is stored as a raw deflate stream that ends with a full flush and has no final block. Its metadata has the
size and CRC-32 of the plain contents. Contents that do not get smaller, such as PNG, are in stored blocks.

Such pieces can be joined without compressing anything again:

- **An archive** is a gzip header, then for each file its tar header, its piece and the padding, then an empty
  final block and the trailer. The CRC-32 of the whole is worked out from those of the parts.
- **One file**, for a browser, is the same with a single piece, sent with `Content-Encoding: gzip`.

Tried in Python, not in Rust or on Workers: three files joined this way were a single gzip member with the right
checksum, and a valid tar. At 3 MB it was 23 bytes smaller than compressing it whole. Many small files will do worse, as
each is compressed by itself.

### Archives

They are made when asked for, and have the same bytes each time: the pieces are kept, not made again, so a newer
compressor changes nothing. This matters as clients check the checksum in the index of mods. That checksum becomes the one of
the archive made from the blobs, no longer of the one received.

Entries are sorted by path, with the same times and owners as `Package::to_archive` writes.

## One bucket

The registries of one organization share a bucket, since an rpak and the mods in it share files. Buckets cost nothing
themselves, so sharing one only saves what is in both.

```text
rmod registry ─┐
               ├─► blob Worker ──► R2
rpak registry ─┘        └────────► who needs what (Durable Object)
```

- **Only the blob Worker has the bucket.** A binding gives access to all of one, so a mistake in one registry could
  otherwise delete the files of the other. The registries reach it by a service binding, and it has no address of its
  own.
- **It knows no packages**: it stores blobs, keeps [who needs them](#removing), and joins pieces to archives.
- **Only what is public goes in.** Saves and packages that not everyone may read need a bucket of their own: knowing
  a hash must never be enough to read those.
- **Testing has its own**, so that it cannot remove what is in use.

**Registries that others host** run as today, with a directory and nothing else. `FsBlobStore` can store the same
blobs, and the registry's own database who needs them. So this is behind a trait in `registry_core`, as `BlobStore`
is now.

## Publishing

An archive of a mod is small (16 MiB at most on Workers), and is sent and checked whole, as now. Its files are then stored
as blobs.

An rpak can unpack to 1 GiB. A Worker has 128 MB of memory, and takes requests of at most 100 MB on Cloudflare's Free and
Pro plans. So the client takes it apart:

1. It sends the index. The registry answers which blobs are missing, and holds those it has for this upload, for a day.
2. It sends each missing blob, large ones in parts.
3. The blob Worker unpacks and hashes what arrives, as a stream. It makes the piece itself, as one that does not end
   as it has to would break archives, and stores it only if the hash and size are right.
4. The client asks to publish. The registry reads the manifest, lockfile, configs, scenes and schemas, and makes the checks
   that reading an archive does.
5. Mods that are left out have to be from a registry where [they can be](rpak-mods.md#known-registries), which has to have them with the
   name, version and content hash of the lockfile. Those of any other have to be in the rpak. If the files of one are not
   stored here yet, as it is from a registry that does not share the bucket, they are downloaded and stored.
6. The blobs are marked as needed by this version, and only then is it recorded.

**A blob counts as there only if something published needs it.** Otherwise one could find out what somebody else is
uploading, or use it before they do.

Checks that hold all of a package in memory today have to be split, as
[the index](rpak-downloads.md#steps) needs too.

## Removing

As `Rc` does in Rust, a blob is removed once nothing refers to it. There are no cycles to worry about, as only packages
refer to blobs. But R2 and a database cannot be changed in one transaction, so this is not a count. A step that is
repeated or lost would make a count wrong, and with one too low, files in use are deleted.

- **Who needs a blob is recorded**, as pairs of a blob and a holder: a published version, or an upload, which ends by
  itself. Adding or removing the same pair twice changes nothing.
- **A published rpak holds** its index and files, and the listings and files of the mods it leaves out, whichever registry
  they are from. A bundled one can then be made for as long as the rpak is there, even if that registry is not.
- **A blob without a holder is not removed at once**, but after seven days, if it still has none.
- **One Durable Object decides**, so that a blob is not removed while an upload is told that it is there. It marks a blob
  before deleting it from R2, and one that is marked counts as missing until that is done.
- **Mistakes leave too much, never too little**: holders are added before a version is recorded, and removed after the
  record is. What is left over can be found by comparing with the registries.

### When it happens

Seldom, today: a version can be yanked but not deleted, and a yanked one can still be downloaded. What is left is uploads
that failed. It becomes useful with

- builds that are only kept for a time, such as those of a game in development;
- versions removed for legal reasons or as malware. Their blobs may be needed by others too, so which hashes must not
  be served has to be recorded apart from who needs them.

So recording holders comes first, as it is hard to make up for later, and removing when something needs it.

## What it costs

Storage gets cheaper, and reading dearer, as R2 charges for each object read ($0.36 per million):

| A million downloads of a game with 1,000 files | |
|---|---|
| As a stored archive | $0.36 |
| Each file by itself, or an archive made from them | $360 |

- **Downloading only what changed** is most of the answer, along with
  [keeping files](rpak-downloads.md#getting-a-build) on the machine.
- **Blobs never change**, so Cloudflare's cache and browsers can keep them for good.
- **Small files** could be stored together, in packs. It should be measured first: a pack is only shared if all in it stays
  the same.
- **Writing** costs $4.50 per million, once for each new blob.
- **Computing** is cheap ($0.02 per million milliseconds), and joining pieces takes little of it.

## Why not

- **Unpacking archives in the Worker** as they come: this is what is done for mods, but rpaks do not fit in its memory, and
  all of one would be uploaded for each change.
- **Compressing again for each download**: it takes more computing, and a new version of the compressor would change
  checksums that were published.
- **Splitting files into chunks**, to share parts of them: compressed assets and compiled mods change all over. It can
  be [added to the index](rpak-downloads.md#open-questions) if games show a need.
- **Storing differences between versions**: reading one would need those before it, and none could be removed by itself.
- **A bucket for each registry**: mods would be stored twice, and a bundled rpak would take files from both anyway.

## Steps

1. Pieces and joining them, in Rust, tested against other tar and gzip tools. Measured on a Worker.
2. The blob Worker, with holders but without removing.
3. The rpak registry on top of it, which has no uploads to change yet.
4. The rmod registry stores files there. It has to before rpaks can be published that leave mods out, and bundled ones
   made. As [nothing has to stay compatible](../../CONTRIBUTING.md#compatibility), mods are published again.
5. Removing.

## Open questions

- **One Durable Object for everything** is simple, but its storage ends at 10 GB. Splitting it by the first digits of the
  hash would do, as each blob is decided on by itself.
- **Mods too large to download in the Worker** from another registry, which may allow more than ours: they could have to be
  in the rpak.
- **Limits for each account**: how much one may upload, and how many files an rpak may have.
- **Making a bundled rpak of thousands of files**: each is a request to R2, of which a Worker can make 10,000 by default.

## Sources

- [R2 pricing](https://developers.cloudflare.com/r2/pricing/). The price of storage is the one from 2027 on;
  subscriptions from before pay $0.015 until March 15, 2027.
- [R2 consistency](https://developers.cloudflare.com/r2/reference/consistency/)
- [Workers limits](https://developers.cloudflare.com/workers/platform/limits/) and
  [pricing](https://developers.cloudflare.com/workers/platform/pricing/)
- [Durable Objects: architecture](https://developers.cloudflare.com/durable-objects/best-practices/architecture-guidance/)
