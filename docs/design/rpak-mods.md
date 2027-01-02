# Rpaks without the mods of registries

Status: draft design, nothing of it is implemented. Today every mod is in the archive, as
[the specification](../spec/rpak.md#archives) says, which changes once this is implemented. How a registry
stores rpaks and mods is in [Storing each file once](registry-storage.md).

An rpak is to hold what is the project's own, and name the mods that a registry has, instead of carrying a copy
of them. One that carries them all can still be made, for where there is no registry to ask.

## Problem

- **The same mods are in every rpak**, and in every version of it. Each is uploaded, stored and downloaded
  again, by people who have them already.
- **What `rpak.lock` says is only checked against the copy.** It pins the version and content hash of each mod,
  which is enough to get the very same files. Where they came from stays the word of whoever made the rpak.

## The rule

There is one format, and one rule in it:

> A mod that `rpak.lock` has from a registry may be left out. Every other file must be there.

| Name | What it is |
|---|---|
| **rpak** | What `rune pack` makes: mods are left out where they can be |
| **bundled rpak** | One with nothing left out, as all are today |

- **Nothing says which one it is.** A reader sees which mods are missing. Some can be there and others not.
- **Mods with a `path`, or locked as `local`, are always there**: nobody else has them.
- **Leaving one out takes a lockfile.** Without one, or for a mod that it does not have, the mod must be there.
- **Which are missing** follows from the lockfile and the directories in `mods/` and `deps/`. The alias of a mod
  comes from `[mods]`, and one without an alias belongs in `deps/`.
- **Once the missing ones are there, all checks are as today**: they are the mods declared and needed, at
  versions that fit, with the content hashes of the lockfile.

Nothing is resolved when an rpak is read. Its author did that, and the lockfile has the answer: picking versions
again could run something that the author never tried.

## Getting the missing mods

1. Look for each by its content hash where mods are kept: the store of [scribe](../../crates/scribe), or the
   [browser's storage](#in-a-browser).
2. Download the others from [the registry that the name of each says](registry-names.md), by name and version.
3. Check the content hash of each, whatever the registry says of it, and keep it.

Yanked versions are downloaded too, as for any project with a lockfile. Natively `scribe::install` does all of this
for project directories. Here it must take only what is locked, and fail where that cannot be had.

### Which registries are asked

Whoever makes an rpak writes its lockfile, and so the hosts in the names there. Opening a file must not make a machine
send requests to wherever it says, such as to a server in the user's own network.

- **Asked**: the [known registries](#known-registries), and those that the user has set up.
- **Any other**: refused, naming the registry and the mods that are wanted from it.
- **`rune pack` leaves out only mods of known registries that keep them for good**, unless told otherwise, so that what it
  makes runs for everyone. It says which others it put in.

### Known registries

There can be more than one registry that everyone is expected to reach, as JSR came to be next to npm. So no rule here is
about one registry: they are about a list, which has only `https://rmod.io` at first. Adding another is a change to the
list, not to the format.

- **Nothing in an rpak says that a registry is known.** The [name of each mod](registry-names.md) says which one it is from, and mods
  of several can be in one project.
- **The list comes with Rune**, and is given to `rpak` and `scribe` by what uses them, as
  [all that is Rune's own](rpak-format.md#what-the-crates-know-of-runtimes). Another runtime can have another list.
- **An older Rune does not know a newer registry.** It refuses as above, and says that a newer Rune may know it, or that
  the user can add it.

Each entry says two things apart:

| | Is asked for mods | Mods are left out of rpaks |
|---|---|---|
| `rmod.io` | Yes | Yes |
| `github.com`, [once it is supported](registry-names.md#github) | Yes | No |

For its mods to be left out, a registry

- keeps every version, with the same files, for good;
- can be read by anyone, over HTTPS and [from any page](#what-the-registry-has-to-allow);
- is run by someone who answers for what is in it, and removes malware.

One that is to go from the list is still asked at first, but its mods are no longer left out, so that rpaks that are around
still run.

**Another API** than that of [`rmod_api`](../../crates/rmod_api) is possible. The entry in the list, or the setting of the user, says which
one a registry has, and scribe and the page need a client for it. All else stays, since files are checked by content hash
wherever they are from.

### When it fails

The message names the mods that are missing and why: no network, a registry that does not answer or is not
trusted, or files with another hash. It says that a bundled rpak needs none of this.

## Which project it is

An rpak is known by the SHA-256 of its archive today: for [the saves of a file](web-exports.md#saves-of-files), and
for what a page keeps. With and without its mods, a project would be two.

It gets a **project hash** instead: a [content hash](../spec/rmod.md#the-content-hash) of the files in the
archive, without those of mods that the lockfile has from a registry, **whether they are there or not**.

- It is the same for an rpak and the bundled one of the same project, however they are compressed.
- It still covers the mods: the lockfile is one of the files, and has their content hashes.
- The mods that are there have to be checked against the lockfile before it can be relied on.

## In a browser

A [page that runs an rpak](web.md) gets missing mods from the registry as well. It does not take a bundled one, and
exporting a page does not make one by itself.

```text
rpak, from where the page is
  └─► each mod of its lockfile, by content hash
        ├─ kept in OPFS ──► use
        └─ missing ──► registry (CORS) ──► check ──► keep, use
```

Compiled mods are kept by content hash [already](web.md#how-it-works). The component itself is needed
only where there is no compiled one from this build of jco.

- **OPFS belongs to an origin**: two sites with the same mod each download it.
- **It can be cleared, or be out of reach**, as in some frames. A mod that is gone is downloaded again. Without
  OPFS the page is to hold mods in memory, where today it fails.
- **Which registries**: a page exported with an rpak may ask those its mods are from, as whoever put it up chose
  both. One that opens any file goes by [the rule above](#which-registries-are-asked).
- **A content security policy** of the site has to allow connecting to the registry.
- **Each registry learns** the address of whoever plays, and which mods. Whoever puts up a page should know that.

### What the registry has to allow

Checked in January 2027: `https://rmod.io` sends no CORS headers, and the code of the registry has none. It needs
`Access-Control-Allow-Origin: *` on reading the index and downloading archives, errors included, or a page
cannot tell what went wrong.

- **Nothing else gets it**: not publishing, accounts, tokens or the web pages.
- **No credentials**: with `*`, browsers send no cookies along.
- **No preflight** is needed, as these are `GET` requests without headers of their own.
- It is in `rmod_registry`, so that registries of others have it too.
- **Single files** come from [a domain of their own](registry-storage.md#sending-files), where it is a setting of the bucket.

Downloads never change, so they get `Cache-Control: public, max-age=31536000, immutable`. The index is asked for
again each time, as it says what is yanked. Other known registries have to do the same.

## When to bundle

With an option of `rune pack`, such as `--bundled`, and never by itself:

- without a network, or in one that cannot reach the registries;
- on a site that does not allow other connections;
- to keep a project for long, or hand it to someone as one file that is sure to run.

A registry for rpaks can offer a bundled one of each version as a download. It
[needs no copy](registry-storage.md#archives) for that.

## What it costs

- **The first run needs a network.** Today running an rpak needs no registry. That only stays so for bundled ones.
- **Projects depend on each registry they have mods from, for as long as they are played.** That versions are never deleted becomes
  more important. Where one has to be, for legal reasons or malware, the rpaks without it no longer run.

## Why not

- **Two formats**, or a field that says which it is: it could contradict what is in the archive, and everything
  that reads one would have to know both.
- **Bundling by default**: the one that is most convenient to hand over would be what everyone stores and
  downloads.
- **The name "slim"** for an rpak without mods: with container images it means that features are left out. "Thin" is
  what other tools say, but what is the default needs no name of its own.
- **Resolving in the registry**, by running scribe there: see [the rule](#the-rule). scribe also needs a file system,
  and waits for the network in a way that Workers cannot.

## Steps

[Names that say which registry](registry-names.md#steps) come first, as they change the lockfile.

1. CORS and caching in `rmod_registry`.
2. The project hash in `rpak`, used for saves and by the page.
3. Reading archives with mods missing, and being given them: in `rpak`, which knows no registry. The specification
   changes here.
4. `rune run` gets them, and `rune pack` leaves them out, with the option to bundle.
5. The page gets them, and keeps them in OPFS.

Each of the first two is of use by itself. `rune pack` must not leave mods out before both ways of running can get
them.

## Open questions

- **A list that is updated by itself**, signed as the [index of runtimes](releasing.md) is, so that an older Rune learns of a
  newer registry.
- **Mirrors**: whether a registry that is gone can be replaced by another with the same files. The content hash
  would make that safe.
- **Mods of private registries** in a browser: they would need a token in the page.
- **Getting mods ahead of time**, to play without a network later.
