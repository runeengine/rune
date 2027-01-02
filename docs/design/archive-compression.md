# Compression of archives

Status: draft design, nothing of it is implemented. Today `.rmod` and `.rpak` files are a tar in
[a single member of gzip](../spec/rmod.md#archives), and nothing else can be read.

How the author of a mod or a project chooses how its archive is compressed. How registries compress what they store is
up to them, and is in [Storing each file once](registry-storage.md#encodings).

## The rule

**An archive is a tar, compressed in any of these ways.** A reader has to take them all, and tells them apart by the first
bytes, never by the name of the file:

| Compression | Starts with | For |
|---|---|---|
| `zstd` | `28 b5 2f fd` | The default: smaller than gzip, and fast to unpack |
| `xz` | `fd 37 7a 58 5a 00` | The smallest |
| `gzip` | `1f 8b` | Tools that know nothing else |
| `none` | Neither, and `ustar` at byte 257 | Trying things, or assets that are all compressed already |

```bash
rune pack --compression xz
```

- **It is a list, not whatever one likes**: a mod that somebody's tools cannot read would be of no use to them. A new
  way is added to the specification and to every reader first, and used by writers after that.
- **Brotli is not in it**, as nothing at its start tells what it is.
- **Files are still called `.rmod` and `.rpak`.** What is in them is the same.
- **Several frames, streams or members after another** are read as one, as the tools of each format do.

## What identifies a package

The [content hash](../spec/rmod.md#the-content-hash), which is of the files and not of the archive. It does not change when a package
is compressed differently.

**The checksum of the archive goes** from the index of mods, as the same version can be sent in any compression. `scribe` checks it
before unpacking and the content hash after. Only the second is left, so unpacking has to be safe with data nobody has checked.
It has to be anyway, for archives that people open themselves.

## Limits

- **What an archive expands to** is limited as now, counted while it is unpacked.
- **Memory**: zstd and xz look back over what was unpacked before, and the archive says how far, up to gigabytes. A reader refuses more
  than 64 MiB, which is what `xz -9` uses. Writers stay below it.

## Steps

1. Readers in `rmod` and `rpak`, which share one. It has to build for the browser and Workers too, so decoders in Rust are
   to be preferred. Which, and what they add to the size of the web runtime, has to be tried.
2. Writers, with `--compression`, and both specifications.
3. The index of mods without the checksum, along with [blobs](registry-storage.md#steps).

## Open questions

- **Packing for the browser**: if a decoder is too large there, pages could ask a registry for another compression, but not a
  plain host of files.
- **The level**: whether to have an option for it. zstd at 19 took 6 seconds for 14 MB, which is long while developing.
