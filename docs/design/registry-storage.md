# Storing each file once

Status: draft design, nothing of it is implemented. Today the rmod registry stores each archive whole, and the
rpak registry stores nothing yet. Limits and prices are from Cloudflare's [documentation](#sources), read
in January 2027.

How the registries for mods and rpaks can store the files in packages instead of archives, each only once, in one
R2 bucket, as small as they get, and remove those that nothing needs any more.

**Storage comes first.** It is paid for every month, for as long as a version exists. Computing and requests are paid once for
each use. So where they are at odds, this design takes what stores less, even if it computes, reads or writes more.

## Problem

Archives are stored under their SHA-256 (`blob_key` in [`rmod_registry`](../../crates/rmod_registry/src/api.rs)), so
only identical ones are shared. When one asset of a game changes, its whole archive is stored again. As versions are
never deleted, this adds up.

A game of 200 MB with 50 versions, each changing 5% of it, in files of their own:

| | Stored | For 1,000 such games, at $0.0185 per GB and month |
|---|---|---|
| Archives | 10 GB | about $185 a month |
| Each file once | 0.69 GB | about $13 a month |

**Mods gain little from this alone**: nearly all of one is a single component, which differs in every version. For them it is
[storing differences](#differences) that helps.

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

### Encodings

A blob is called by its plain contents, so **how it is stored can be anything, and can change at any time** without anyone
noticing. Its metadata says how: `zstd`, `xz`, `brotli`, `none`, or `delta` with the blob it is a difference to. More can be
added, as only the blob Worker reads them. It has nothing to do with [how the package was compressed](archive-compression.md).

1. **When it arrives**, a blob is stored with fast zstd, so that publishing does not wait.
2. **Later, a job tries them all** and keeps the smallest, whatever it took. It reads the new object back and checks its hash before it
   replaces the old one.
3. **When there is a better encoding**, the job goes over what is there.

The job does not fit in a Worker, which has 128 MB of memory. It runs in a Cloudflare Container, started from a queue.

Two versions after another of three wasm files from npm, in bytes, each at its highest level but gzip (6, as Rune uses today):

| | Plain | gzip | zstd 19 | brotli 11 | xz 9e | Difference |
|---|---|---|---|---|---|---|
| esbuild 0.28.2 | 13,978,850 | 3,783,875 | 2,818,318 | 2,678,528 | 2,615,800 | 707,113 |
| resvg 2.6.2 | 2,478,606 | 950,547 | 767,106 | 692,224 | 680,308 | 871 |
| tree-sitter 0.27.3 | 848,024 | 306,420 | 261,902 | 247,425 | 236,756 | 116,164 |

So xz takes 23 to 31% less than gzip, and a difference 62% less or better. The differences
here are from the older version to the newer. The other way around, as below, it was 688,585 for esbuild. These are small steps between
versions, and not mods of Rune, which have to be measured. Images and sound that are compressed already will gain little from either.

### Differences

A file of an older version is stored as its difference to the same path in the version after it, made with zstd (`--patch-from`). The
**newest is always whole**, as it is read the most.

```text
0.1.0 ──► 0.1.1 ──► 0.1.2 (whole)
```

- **When a version is published**, the job makes the differences for the one before it, and keeps them where they are
  the smallest.
- **Chains end**: after 16 differences comes a whole blob. Reading the oldest takes 17 reads, and time for each step. Unpacking one
  of the 14 MB above took 0.03 seconds.
- **Only if both files together have at most 64 MiB**, as unpacking needs both in memory. Larger ones are stored whole.
- **Never in a circle**: a file can change back, so that an old blob is in the newest version again. Before storing a difference, the
  job follows the chain from the other blob, and leaves it if it leads back.
- **The other blob is needed by the difference**, which is [one more holder](#removing). When nothing else holds it, those that
  build on it are stored anew first, so that it can go.

### Versions few read

Files that no newest version has go to R2's Infrequent Access: $0.01 per GB and month instead of $0.0185, but $0.01 for each GB read,
and at least 30 days are paid. That is less as long as a file is read less than 0.85 times a month, not counting what the cache
answers. One read more often is copied back. Here storage does not come first at any price: with everything in there, a
popular game would cost more for reading than it saves.

### Archives

They are made when asked for: blobs are unpacked, put into a tar, and compressed in the one way that was [chosen when
publishing](archive-compression.md#in-a-registry). A client cannot ask for another. They are not stored, only kept in the cache, which so has one
of each version.

Their bytes can differ each time, so nothing may depend on them. Clients check [the content
hash](archive-compression.md#what-identifies-a-package).

**One file** has one form too, for the same reason: gzip, with `Content-Encoding`, as every browser undoes that. It cannot be what was chosen for
a version, as versions with different ones share files.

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
- **It knows no packages**: it stores blobs, keeps [who needs them](#removing), and makes archives. The registries tell it which
  blobs may be [differences](#differences) to which.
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
3. The blob Worker unpacks and hashes what arrives, as a stream, and stores it only if the hash and size are right.
4. The client asks to publish, and says [how archives are to be compressed](archive-compression.md#in-a-registry). The registry reads the manifest, lockfile, configs, scenes and schemas, and makes the checks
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
and [differences](#differences) refer to blobs, and those are kept from forming any. But R2 and a database cannot be changed in one transaction, so this is not a count. A step that is
repeated or lost would make a count wrong, and with one too low, files in use are deleted.

- **Who needs a blob is recorded**, as pairs of a blob and a holder: a published version, a difference, or an upload, which
  ends by itself. Adding or removing the same pair twice changes nothing.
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
- **Writing** costs $4.50 per million, two or three times for each blob: when it arrives, by the job, and as a difference.
- **Making archives** costs computing each time that the cache has none ($0.02 per million milliseconds).

The job pays off slowly. zstd, xz and the difference for esbuild took about 24 seconds together, or $0.0009 in a Container with one CPU and 6 GiB. An older version
then takes 3.1 MB less than with gzip, which is $0.00006 a month, so about 16 months. But Cloudflare's paid plan includes 375 minutes of
computing a month, enough for some 900 such files. And versions stay for good.

## Why not

- **Unpacking archives in the Worker** as they come: this is what is done for mods, but rpaks do not fit in its memory, and
  all of one would be uploaded for each change.
- **Storing pieces that can be joined to an archive** without compressing again: this was the design before. It takes the
  least computing, but ties storage to gzip, or to whatever archives use, and leaves no room for differences.
- **Splitting files into chunks**, to share parts of them: [differences](#differences) do that already, except for large files. It can
  be [added to the index](rpak-downloads.md#open-questions) if games show a need.
- **Differences from older to newer**, the other way around: the newest version, which most people want, would be the slowest.
- **A bucket for each registry**: mods would be stored twice, and a bundled rpak would take files from both anyway.

## Steps

1. [Archives in any compression](archive-compression.md), checked by their content hash only.
2. The blob Worker, with holders, encodings in the metadata and fast zstd, but without removing.
3. The rpak registry on top of it, which has no uploads to change yet.
4. The rmod registry stores files there. It has to before rpaks can be published that leave mods out, and bundled ones
   made. As [nothing has to stay compatible](../../CONTRIBUTING.md#compatibility), mods are published again.
5. The job: first the smallest encoding, then differences, then Infrequent Access. Each is of use by itself, and works on what is
   stored already.
6. Removing.

## Open questions

- **How much it is for real mods and games**, before the job is built.
- **Small files compress badly by themselves.** Those that are published together could be compressed together, but are then only
  shared and removed together. Differences help from the second version on.
- **Differences for clients**: one that has the version before could get just the difference.
- **The limits** of 16 steps and 64 MiB are guesses.

- **One Durable Object for everything** is simple, but its storage ends at 10 GB. Splitting it by the first digits of the
  hash would do, as each blob is decided on by itself.
- **Mods too large to download in the Worker** from another registry, which may allow more than ours: they could have to be
  in the rpak.
- **Limits for each account**: how much one may upload, and how many files an rpak may have.
- **Making a bundled rpak of thousands of files**: each is a request to R2, of which a Worker can make 10,000 by default.

## Sources

- [R2 pricing](https://developers.cloudflare.com/r2/pricing/). The price of storage is the one from 2027 on;
  subscriptions from before pay $0.015 until March 15, 2027.
- [R2 storage classes](https://developers.cloudflare.com/r2/buckets/storage-classes/)
- [Containers pricing](https://developers.cloudflare.com/containers/platform/pricing/)
- [R2 consistency](https://developers.cloudflare.com/r2/reference/consistency/)
- [Workers limits](https://developers.cloudflare.com/workers/platform/limits/) and
  [pricing](https://developers.cloudflare.com/workers/platform/pricing/)
- [Durable Objects: architecture](https://developers.cloudflare.com/durable-objects/best-practices/architecture-guidance/)
