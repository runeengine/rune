# Storing each file once

Status: draft design, nothing of it is implemented. Today the rmod registry stores each archive whole, and the
rpak registry stores nothing yet. Limits and prices are from Cloudflare's [documentation](#sources), read
in January 2027.

How the registries for mods and rpaks can store the files in packages instead of archives, each only once, in R2
buckets that they share, and remove those that nothing needs any more.

**Storage comes first.** It is paid for every month, for as long as a version exists. Computing and requests are paid once for
each use. So where they are at odds, this design takes what stores less, even if it computes, reads or writes more. The one
exception is that whole files are stored [as they are sent](#encodings), at a level that does not take long, which takes 15 to 20% more than the
smallest there is.

## Words

- **Contain**: a package has the file as one of its own. An rpak contains what is in it when
  [the mods of registries are left out](rpak-mods.md#the-rule). What a bundled one has besides is contained by those mods, not by the rpak.
- **Need**: it would be missed if it went. A file is needed by the versions that contain it, rpaks that use a mod with it,
  [differences](#differences) to it, and uploads that are going on.
- **Newest version**: of the releases that are not yanked, the one with the highest number. If there is none, the highest
  prerelease that is not yanked. When it was published does not matter: 1.0.5 is not the newest if there is a 1.1.0.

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

A blob is called by its plain contents, so **how it is stored can change at any time** without its name changing. It is stored in one of
three ways. It has nothing to do with [how the package was compressed](archive-compression.md).

| | For |
|---|---|
| **Brotli** | Every file that is whole. Sent just as it is stored |
| **Plain** | Files that do not get smaller, such as PNG. Also sent as they are |
| **[Difference](#differences)** | Files of older versions. Has to be made whole before it is sent |

1. **When it is published**, a file is compressed with Brotli at a fast level (5), so that publishing does not wait. If that does not save at least
   1%, it is stored plain, and stays so.
2. **Later, a job** replaces it with Brotli at a higher level (9), or with a difference. It reads the new object back and
   checks its hash before the old one goes.
3. **Files that wait for the job are watched.** What is to be done is recorded with the blob, not only in a queue. A job that fails is
   run again, a regular search finds what was forgotten, and somebody is told when files wait for more than two days
   without [a limit](#limits-for-each-account) being the reason.

The window of Brotli is 4 MiB (`lgwin` 22). One of 16 MiB, the largest that browsers take, was slower at level 9 and made nothing smaller.
The job runs in a Cloudflare Container, started from a queue, as making differences takes too much memory for a Worker.

Two versions after another of three wasm files from npm, in bytes:

| | Plain | gzip 6, as today | Brotli 5 | Brotli 9 | xz 9e | Difference |
|---|---|---|---|---|---|---|
| esbuild 0.28.2 | 13,978,850 | 3,783,875 | 3,162,977 | 3,063,452 | 2,615,800 | 707,113 |
| resvg 2.6.2 | 2,478,606 | 950,547 | 829,989 | 813,683 | 680,308 | 871 |
| tree-sitter 0.27.3 | 848,024 | 306,420 | 277,745 | 272,034 | 236,756 | 116,164 |

The differences here are from the older version to the newer. The other way around, as below, it was 688,585 for esbuild. These are small
steps between versions, and not mods of Rune, which have to be measured. Images and sound that are compressed already will gain little.

How fast the levels are, for esbuild on one core of a cloud machine:

| Brotli | 1 | 4 | 5 | 6 | 9 | 10 | 11 |
|---|---|---|---|---|---|---|---|
| Bytes | 4,209,985 | 3,482,718 | 3,162,977 | 3,130,271 | 3,063,452 | 2,778,308 | 2,678,528 |
| MB of plain contents per second | 194 | 56 | 33 | 25 | 9 | 0.7 | 0.4 |

Level 5 is the last before it gets slow for little gain, and 9 the last before it gets very slow. `workerd`, which Workers run on, took 0.4 seconds for the same file and made
the same bytes.

### Differences

A file of an older version can be stored as its difference to the one in the version after it, made with zstd (`--patch-from`). The
**newest is always whole**, as it is read the most.

```text
0.1.0 ──► 0.1.1 ──► 0.1.2 (whole)
```

**Which files**: those that only one package contains, and that are not in the newest version of it. What several packages
contain stays whole, as a shared file is likely to be read, and no single order of versions says what comes after it.

**Difference to what**: the file at the same path, in the version of the same package with the next higher number. If a file is in
several versions, this goes from the highest of them. Without such a file it stays whole, as does the highest prerelease when it is above the
newest release.

- **Only where it is the smallest**, compared with Brotli at level 9.
- **Chains end**: after 16 differences comes a whole blob. Reading the oldest takes 17 reads, and time for each step.
- **Only if both files together have at most 64 MiB**, as unpacking needs both in memory. Larger ones are stored whole.
- **Never in a circle**: a file can change back, so that an old blob is in a newer version again. Before storing a difference, the
  job follows the chain from the other blob, and leaves it if it leads back.
- **The other blob is needed by the difference**, and so [stays](#removing).
- **A version published in between**, such as 1.0.5 after 1.1.0, does not change differences that are there. They are still right.

**It becomes whole again** when

- another package contains the file too;
- the file is in the newest version again, as newer ones were yanked or a new one has it once more.

The job does this, first with the fast level. Until then it is still sent, from the difference.

### Versions few read

Differences go to R2's Infrequent Access: $0.01 per GB and month instead of $0.0185, but $0.01 for each GB read,
and at least 30 days are paid. That is less as long as one is read less than 0.85 times a month, not counting what the cache
answers. One read more often is copied back. Whole files stay in standard storage: they are [read without our code
running](#sending-files), so that nothing of ours would count how often.

### Archives

They are made when asked for: blobs are unpacked, put into a tar, and compressed in the one way that was [chosen when
publishing](archive-compression.md#in-a-registry). A client cannot ask for another. They are not stored, only kept in the cache, which so has one
of each version.

Their bytes can differ each time, so nothing may depend on them. Clients check [the content
hash](archive-compression.md#what-identifies-a-package).

An archive over 512 MB is not cached by Cloudflare, and made again for each download.

## Sending files

**One file has one form**: Brotli, with `Content-Encoding: br`, or plain if it does not get smaller. It cannot be what was chosen for the
archive of a version, as versions with different ones share files.

```text
page, scribe ─┬─► files' own domain ──► cache ──► public bucket      whole files, no Worker
              └─► (404) registry ─────► cache ──► Worker             differences, made whole
```

1. **The public bucket has a domain of its own**, connected to it in R2. Cloudflare answers from its cache, or else straight from the
   bucket. No Worker runs, and what the cache has costs nothing.
2. **If it is not there** (404), the client asks the registry for it. That has the [cache in front of its
   Worker](https://developers.cloudflare.com/workers/cache/), which so only runs if the cache has nothing. It makes the file whole, compresses it with Brotli at
   level 5 and sends that.

- **The registry answers for any published file**, whole ones too, so that it does not matter if one changes its form meanwhile.
- **A new form is written before the old one is deleted**, for the same reason.
- **How long it is cached** is in the metadata of each object: a year and `immutable` for those that are done, an hour for those that
  [wait for the job](#encodings), so that the smaller form takes over soon.
- **`no-transform`** is there too, so that Cloudflare sends what is stored. Clients have to understand Brotli, as browsers do over HTTPS.
  Our own need it added.
- **A cache rule** has to make everything on that domain cacheable, as Cloudflare else goes by file extensions, which blobs do not have.
- **CORS** is a setting of the bucket: `GET` from every origin, [as for the registry](rpak-mods.md#what-the-registry-has-to-allow).
- **The domain is not that of a registry**, so that a file that is a web page cannot act in the name of whoever is signed in.
- **Files over 512 MB** are not cached, but still come straight from the bucket.

Checked in January 2027, in the documentation but for the last two:

| | |
|---|---|
| Answering from the cache without a Worker | Yes, both for a bucket's domain and for a Worker. For a Worker, such an answer is still paid as a request |
| Straight from R2 when the cache has nothing | Yes, with a domain on the bucket |
| Sending stored Brotli with `Content-Encoding` | Yes: R2 keeps the header with the object, and Cloudflare passes Brotli on to those who take it |
| How long the cache keeps something | No longest time is documented, only shortest ones. What is not asked for goes earlier, whatever the header says |
| Largest file in the cache | 512 MB on Free, Pro and Business, 5 GB on Enterprise. For the cache of Workers, 512 MB on every plan for now |
| Compressing with Brotli in a Worker | Yes, with `node:zlib`. Tried in `workerd` |
| Making a file whole in a Worker | Not with `node:zlib`, which fails in `workerd` though it works in Node. The `zstd-safe` crate as WebAssembly does: 0.5 seconds for 14 MB, with Brotli |

Not tried at Cloudflare itself. What is near the 64 MiB may not fit into the 128 MB of a Worker, as it is compressed
there too. Then it is done in the Container.

## Buckets

The registries of one organization share buckets, since an rpak and the mods in it share files. Buckets cost nothing
themselves, so sharing them only saves what is in both. There are two, as a domain opens all of a bucket:

| | Has | Who can read it |
|---|---|---|
| **Public** | Whole files of published versions | Anyone who knows the hash |
| **Private** | Uploads that are not published yet, and differences | Only the blob Worker and the job |

```text
rmod registry ─┐               ┌─► public bucket ──► domain of its own
               ├─► blob Worker ┼─► private bucket
rpak registry ─┘               └─► who needs what (Durable Object)
```

- **Only the blob Worker and its job have the buckets.** A binding gives access to all of one, so a mistake in one registry could
  otherwise delete the files of the other. The registries reach it by a service binding, and it has no address of its
  own.
- **It knows no packages**: it stores blobs, keeps [who needs them](#removing), and makes archives. The registries tell it which
  package contains a blob, and what it may be a [difference](#differences) to.
- **Only what is public, or is to be, goes in.** Saves and packages that not everyone may read need buckets of their own: knowing
  a hash must never be enough to read those.
- **Testing has its own**, so that it cannot remove what is in use.

**Registries that others host** run as today, with a directory and nothing else. `FsBlobStore` can store the same
blobs, and the registry's own database who needs them. So this is behind a trait in `registry_core`, as `BlobStore`
is now. They send the files themselves.

## Publishing

An archive of a mod is small (16 MiB at most on Workers), and is sent and checked whole, as now. Its files are then stored
as blobs.

An rpak can unpack to 1 GiB. A Worker has 128 MB of memory, and takes requests of at most 100 MB on Cloudflare's Free and
Pro plans. So the client takes it apart:

1. It sends the index, which has the size of every file. The registry refuses what goes over [a limit](#limits-for-each-account), else answers
   which blobs are missing. Those it has are needed by this upload, for a day.
2. It sends each missing blob, large ones in parts.
3. The blob Worker unpacks and hashes what arrives, as a stream, compresses it with fast Brotli, and stores it in the private bucket, only if the
   hash and size are right.
4. The client asks to publish, and says [how archives are to be compressed](archive-compression.md#in-a-registry). The registry reads the
   manifest, lockfile, configs, scenes and schemas, and makes the checks that reading an archive does.
5. Mods that are left out have to be from a registry where [they can be](rpak-mods.md#known-registries), which has to have them with the
   name, version and content hash of the lockfile. Those of any other have to be in the rpak. If the files of one are not
   stored here yet, as it is from a registry that does not share the bucket, they are downloaded and stored.
6. The blobs are marked as needed by this version, and only then is it recorded.
7. The files move to the public bucket, and wait for the job. Until they are there, [the registry sends them](#sending-files).
8. Files that this leaves out of the newest version wait for the job as well, to become [differences](#differences). So do those of this
   version, if it is not the newest itself. Yanking does the same, for the files of the versions it changes the newest to and from.

**A blob counts as there only if something published needs it.** Otherwise one could find out what somebody else is
uploading, or use it before they do.

Checks that hold all of a package in memory today have to be split, as
[the index](rpak-downloads.md#steps) needs too.

## Removing

As `Rc` does in Rust, a blob is removed once nothing refers to it. There are no cycles to worry about, as only packages
and [differences](#differences) refer to blobs, and those are kept from forming any. But R2 and a database cannot be changed in one transaction, so this is not a count. A step that is
repeated or lost would make a count wrong, and with one too low, files in use are deleted.

- **Who needs a blob is recorded**, as pairs of a blob and who needs it: a published version, a difference, or an upload, which
  ends by itself. Adding or removing the same pair twice changes nothing. For a version it also says whether it
  [contains](#words) the blob.
- **A published rpak needs** its index and files, and the listings and files of the mods it leaves out, whichever registry
  they are from. A bundled one can then be made for as long as the rpak is there, even if that registry is not.
- **A blob that nothing needs is not removed at once**, but after seven days, if that is still so. One that a difference needs stays for
  as long as that does.
- **One Durable Object decides**, so that a blob is not removed while an upload is told that it is there. It marks a blob
  before deleting it from R2, and one that is marked counts as missing until that is done.
- **Mistakes leave too much, never too little**: needs are added before a version is recorded, and removed after the
  record is. What is left over can be found by comparing with the registries.

### When it happens

Seldom, today: a version can be yanked but not deleted, and a yanked one can still be downloaded. What is left is uploads
that failed. It becomes useful with

- builds that are only kept for a time, such as those of a game in development;
- versions removed for legal reasons or as malware. Their blobs may be needed by others too, so which hashes must not
  be served has to be recorded apart from who needs them. Such a file leaves the public bucket and is purged from the cache.

So recording who needs what comes first, as it is hard to make up for later, and removing when something needs it.

## Limits for each account

An account is one of [those shared by the registries](shared-accounts.md), so that mods and rpaks count together. The numbers are a first guess:

| | In the first 30 days | After |
|---|---|---|
| Versions published | 20 a day | 100 a day |
| New contents, before compression | 2 GB a day | 10 GB a day |
| Stored in all, as compressed | 5 GB | 50 GB |
| Computing by the job | 10 minutes a day | 60 minutes a day |

- **New contents** are files that are not stored yet. One that somebody published already does not count.
- **Stored in all** counts each file that a package of the account contains once, at the size it is stored with now. A file that
  others contain too counts in full for each, so that nobody's use changes with what others do.
- **Over the first three, publishing is refused**, before anything is uploaded, saying which limit it is and when or how it can go on.
- **Over the last, files wait** until the next day, and are sent as they are until then. The fast Brotli when publishing does not
  count.
- **More on request**: someone who needs it asks, and the limits of that account are raised.
- **For all accounts together** there are limits for each day too, as many accounts could be made to get around these. Somebody is told
  before they are reached, and when they are. Publishing is then refused, or the job waits, for everyone without raised limits.

The job gets through about 8 MB a second with Brotli, and 1.5 MB with differences. So 10 minutes are some 5 GB of plain contents with the
first and 0.9 GB with the second, and 60 minutes some 30 GB and 5 GB. Only who replaces many files every day has to wait.

## What it costs

Storage gets cheaper, and reading dearer where the cache has nothing, as R2 charges for each object read ($0.36 per million):

| A million downloads of a game with 1,000 files | If the cache has nothing | If it has 99% |
|---|---|---|
| As a stored archive | $0.36 | Less than $0.01 |
| Each whole file by itself | $360 | $3.60 |

- **Downloading only what changed** is most of the answer, along with
  [keeping files](rpak-downloads.md#getting-a-build) on the machine.
- **Blobs never change**, so Cloudflare's cache and browsers can keep them for long.
- **What goes through a Worker** costs $0.30 per million requests besides, even from its cache: for the billion files above it would be
  $300. That is why whole files do not.
- **Writing** costs $4.50 per million, three or four times for each blob: uploaded, published, by the job, and as a difference.
- **Making archives and files from differences** costs computing each time that the cache has none ($0.02 per million milliseconds).

**The job pays off slowly.** In a Container with one CPU and 6 GiB, a second costs $0.000035:

| esbuild | Takes | Costs | Saves, next to Brotli 5 | Pays off after |
|---|---|---|---|---|
| Brotli 9 | 1.7 s | $0.00006 | 0.10 MB, $0.0000018 a month | Some 3 years |
| Difference | 10 s | $0.0003 | 2.47 MB, $0.000046 a month | 7 months |

Cloudflare's paid plan includes 250 minutes a month at that size, which is enough for some 1,300 such files with both.

**Not level 11**: it would save another 0.38 MB, but takes 33 seconds, and storing less would only pay for that after some 11 years.

## Why not

- **Unpacking archives in the Worker** as they come: this is what is done for mods, but rpaks do not fit in its memory, and
  all of one would be uploaded for each change.
- **xz, or whatever is smallest, for whole files**: it takes 13 to 16% less than Brotli at level 9, but browsers do not undo it, so that each file would have
  to be compressed again to be sent.
- **gzip for single files**: every client knows it, but it is larger, and would be another form than the stored one.
- **Differences for files that several packages contain**: each has another order of versions, and a change in one package could make files
  of another slower.
- **Storing pieces that can be joined to an archive** without compressing again: this was the design before. It takes the
  least computing, but ties storage to gzip, or to whatever archives use, and leaves no room for differences.
- **Splitting files into chunks**, to share parts of them: [differences](#differences) do that already, except for large files. It can
  be [added to the index](rpak-downloads.md#open-questions) if games show a need.
- **Differences from older to newer**, the other way around: the newest version, which most people want, would be the slowest.
- **One bucket, with a rule about which names can be read**: a mistake in the rule would open uploads that are not published.
- **A bucket for each registry**: mods would be stored twice, and a bundled rpak would take files from both anyway.

## Steps

1. [Archives in any compression](archive-compression.md), checked by their content hash only.
2. The blob Worker with both buckets, who contains and needs what, fast Brotli and plain files, but without removing. With it the
   domain for files, and Brotli in our clients.
3. The rpak registry on top of it, which has no uploads to change yet, with the [limits](#limits-for-each-account).
4. The rmod registry stores files there. It has to before rpaks can be published that leave mods out, and bundled ones
   made. As [nothing has to stay compatible](../../CONTRIBUTING.md#compatibility), mods are published again.
5. The job: first differences, which save the most, then Brotli at level 9, then Infrequent Access. Each is of use by itself, and works on what is
   stored already.
6. Removing.

## Open questions

- **How much it is for real mods and games**, before the job is built.
- **Small files compress badly by themselves.** Those that are published together could be compressed together, but are then only
  shared and removed together. Differences help from the second version on.
- **Differences for clients**: one that has the version before could get just the difference.
- **16 steps, 64 MiB**, the 1% for plain files and the limits for accounts are guesses, and those for all accounts together have no
  numbers yet.
- **Level 9 when publishing already**: it is fast enough for that, perhaps in a Worker too. Whole files would then be done at once, and the job
  would only make differences.
- **Versions cannot be deleted**, so an account that has reached what it may store can only ask for more.
- **One Durable Object for everything** is simple, but its storage ends at 10 GB. Splitting it by the first digits of the
  hash would do, as each blob is decided on by itself.
- **Mods too large to download in the Worker** from another registry, which may allow more than ours: they could have to be
  in the rpak.
- **How many files an rpak may have.**
- **Making a bundled rpak of thousands of files**: each is a request to R2, of which a Worker can make 10,000 by default.

## Sources

- [R2 pricing](https://developers.cloudflare.com/r2/pricing/). The price of storage is the one from 2027 on;
  subscriptions from before pay $0.015 until March 15, 2027.
- [R2 public buckets](https://developers.cloudflare.com/r2/buckets/public-buckets/) and [CORS](https://developers.cloudflare.com/r2/buckets/cors/)
- [R2 metadata](https://developers.cloudflare.com/r2/api/s3/extensions/)
- [Largest files in the cache](https://developers.cloudflare.com/cache/concepts/default-cache-behavior/#cacheable-size-limits),
  [how long it keeps them](https://developers.cloudflare.com/cache/concepts/retention-vs-freshness/) and
  [content compression](https://developers.cloudflare.com/speed/optimization/content/compression/)
- [Workers Cache](https://developers.cloudflare.com/workers/cache/), its [limits](https://developers.cloudflare.com/workers/cache/limitations/), and
  [`node:zlib` in Workers](https://developers.cloudflare.com/workers/runtime-apis/nodejs/zlib/)
- [R2 storage classes](https://developers.cloudflare.com/r2/buckets/storage-classes/)
- [Containers pricing](https://developers.cloudflare.com/containers/platform/pricing/)
- [R2 consistency](https://developers.cloudflare.com/r2/reference/consistency/)
- [Workers limits](https://developers.cloudflare.com/workers/platform/limits/) and
  [pricing](https://developers.cloudflare.com/workers/platform/pricing/)
- [Durable Objects: architecture](https://developers.cloudflare.com/durable-objects/best-practices/architecture-guidance/)
