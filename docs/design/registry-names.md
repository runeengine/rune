# Names of mods in several registries

Status: draft design, nothing of it is implemented. Today a scope is written with an `@`, as in `@alice/enemies`, which the
specifications and the other design documents still have. A name says nothing of a registry, and only one is used at a
time: the one in `RUNE_REGISTRY`, or given with `--registry`.

How a mod is named once there is more than one registry, when two of them can each have an `alice/enemies`, made by
different people. Each mark in a name gets one meaning:

```text
github.com:alice/enemies@0.1
│          │     │       └─ versions, where a mod is asked for
│          │     └───────── name
│          └─────────────── scope
└────────────────────────── registry, left out for rmod.io
```

## Problem

- **Published names are for good.** A mod names those it depends on in `rmod.toml`, which its content hash covers. What a
  name means has to be settled before there is a second registry.
- **One name is taken for one mod** everywhere: a project has [one version of it](../spec/rpak.md#what-mods-depend-on),
  `deps/` has one directory, and other mods reach its components [by it](mod-api.md#names), in compiled code.
- **Who is meant depends on a setting.** With another `RUNE_REGISTRY`, `alice/enemies@1` gets whatever that registry calls
  so. Somebody can take the name of a private mod in a public registry, and wait for a machine without the setting.

## The name has the registry in it

| Written | The mod |
|---|---|
| `alice/enemies` | The one in `rmod.io` |
| `mods.example.com:alice/enemies` | The one in the registry of that host |
| `enemies` | One in no registry: given by `path`, or added to the store by hand. As today |

```toml
[mods]
enemies = "alice/enemies@0.1"
bosses = "mods.example.com:alice/enemies@2"
```

**This is the whole name, wherever a mod is named**: `name` in its own `rmod.toml`, `[mods]`, `[dependencies]`, `rpak.lock`, `deps/`, the
store, components and messages. Two mods are the same if their names are the same text, as now. So nothing else has to learn of
registries: the two mods above are as different as `alice/enemies` and `bob/enemies`, and a project can have both.

```text
rmod:component/alice/enemies/enemy
rmod:component/mods.example.com:alice/enemies/enemy
```

### In paths

In `deps/` and in the store, the first directory says which registry the name is from, for `rmod.io` too. It is `local` for names
that are in none:

| Name | Directory |
|---|---|
| `alice/enemies` | `deps/rmod.io/alice/enemies/` |
| `mods.example.com:alice/enemies` | `deps/mods.example.com/alice/enemies/` |
| `enemies` | `deps/local/enemies/` |

- **There is no `:`**, as Windows allows none in the name of a file, and [the format](../spec/rmod.md#paths) none in a path.
- **The name follows from the directory**: below `local` it is one directory, and below a host two. Without the first,
  `deps/alice/enemies/` could also be a directory inside a mod called `alice`.
- **Each level has one kind of thing**: hosts and mods are not side by side. `local` cannot be a host, as it has no `.`.
- **It goes by the name, not by `source`** in the lockfile: an `alice/enemies` that was added to the store by hand is below `rmod.io`.

### Without an `@`

npm marks scopes with one because it had names without a scope first, and JSR works with npm. Here registries have only taken mods in a
scope, and the `/` shows that there is one.

- **The `@` only parts a name from versions.** It was both, so what reads a name had to look for the second one.
- **PowerShell** takes an `@` at the start of an argument for syntax of its own, so that names had to be in quotes.
- **On GitHub**, `@alice` in an issue or a commit notifies whoever is called so there.
- **What is lost**: people who know npm see less quickly that it is a scope. And a command that takes either a name or a path cannot
  tell `alice/my_game` from a directory. None does today. One that is to would have paths start with `./`.

### Rules

- **The host** is a DNS name in lowercase, with at least one `.`, in its ASCII form. It has no port, path or scheme, and a
  `:` after it. So it cannot be taken for a scope or a bare name, which have neither.
- **A name with a host has a scope**: registries only take mods in one.
- **`rmod.io:` is refused**, as each mod is to have one name only.
- **A name means the same everywhere**, in a project, in a mod, and in whichever registry that mod is. A mod in
  `mods.example.com` that depends on `bob/paths` gets the one in `rmod.io`, and writes the host for one beside it.
- **Scopes belong to a registry.** `alice` in two of them need not be the same person. So whatever shows a name shows the
  host too, and never shortens it.

### Where a registry is

It is at `https://<host>/`. A setting of the user can give another address for a host, and replaces `RUNE_REGISTRY` for
getting mods:

```toml
[registries]
"rmod.io" = "https://mirror.example.com/rmod"     # a mirror
"mods.example.com" = "http://localhost:8080"      # one that is being tested
```

The name stays that of the registry, whatever it is reached by. The entries of the
[known registries](rpak-mods.md#known-registries) can have an address too, so that one can move without a change to any mod.

`scribe publish` and `scribe search` still take `--registry`. Publishing takes the registry from the name if there is none.

### In the lockfile

`source` no longer has an address, which would say the same as the name, or contradict it. It is `registry` or `local`:

```toml
[[mod]]
name = "mods.example.com:alice/enemies"
version = "2.0.1"
source = "registry"
content_hash = "6ee4d01132d13faddfa7c3348109faa9069c4e772ba5fd8b2f164b5627023517"
```

So a lockfile is the same with and without a mirror, and whoever makes an rpak cannot put any address they like in it: what is
left is the host of a registry, which is [only asked if it is known or set up](rpak-mods.md#which-registries-are-asked).

## Publishing

- **A registry takes only mods with its own name in theirs**: those without a host if it is `rmod.io`, and those with its own if
  not. It knows its host from a setting, as it may be reached by another.
- **Dependencies can be in other registries.** That they are there is checked where they are. Today all have to be in the
  same one.
- **A registry whose mods [can be left out](rpak-mods.md#known-registries) takes only dependencies in such registries**, as the others
  may not be there for everyone, or for long. One of a company can allow its own as well.
- **The same mod in two registries is two mods**, with a name each, and so with other content hashes. Their components are not the same
  either. An author should choose one.

## GitHub

Mods can come from releases on GitHub too, without a registry. Nothing does this today. It fits the same rule:
`github.com` is a host like any other, with [another API](rpak-mods.md#known-registries).

```toml
[mods]
enemies = "github.com:alice/enemies@0.1"     # github.com/alice/enemies
```

| | |
|---|---|
| The mod | The repository `alice/enemies`. One has one mod |
| Its versions | Releases with the tag `v<version>`, as in `v0.1.2`. Drafts and other tags are passed over |
| The files | The one `.rmod` that is attached to the release. With none, or several, there is no such version |
| `source` in the lockfile | `registry`, as the name says the rest |

- **The mod calls itself that** in its `rmod.toml`, and its version is that of the tag, or it is refused. So a fork has to
  take its own name, and a mod that is in `rmod.io` as well is [another mod](#publishing).
- **Nothing is built.** Repositories have the source, and seldom the component. The author attaches what was packaged, best from
  CI.
- **What a version depends on** is only in its archive, as GitHub has no index of it. scribe downloads those it considers, the
  newest first, and keeps them in the store.
- **Nothing can be yanked.** An author can only delete a release.
- **Some repositories cannot be named**: those with a `.`, and owners with a `_`, have no name that a mod can have. Upper case
  does not matter to GitHub, so names are written in lower case.
- **60 requests an hour** is what GitHub's API allows without signing in, for each address. A lockfile keeps them few: what is
  locked and stored asks for nothing. A token can be given as for registries, with `scribe login`.

### What it is not good for

An author can delete a release or the repository, and change what is attached unless the repository has
[immutable releases](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases). Changed files are
noticed by their content hash, but are gone all the same. So

- **`rune pack` always puts these mods in the rpak.** Whoever gets it never asks GitHub, and it runs when the release is gone.
- **Browsers need not ask it either**, and could not: release files come without CORS headers (tried in January 2027).
- **Mods in `rmod.io` cannot depend on them**, by the [rule for publishing](#publishing). Mods on GitHub can depend on those in
  `rmod.io`.

For a mod that others are to build on, a registry is the better place.

### Commits

A commit or branch, such as a fix in a fork, cannot be named. It would take building the mod on the machine of whoever uses it, with
the tools it needs, and running its build scripts. Cloning it and giving its `path` does the same today. If it is ever added, it is
for projects only, with a `source` of its own in the lockfile, and such mods are put in the rpak too.

## Why not

- **A short name for each registry**, as in `other:alice/enemies`: someone has to hand them out, and one's own registry would have
  none, or one that means something else elsewhere. Hosts are handed out already. Names get longer, but
  are written once, with a short alias.
- **A `/` after the host**, as in `github.com/alice/enemies`: names would be the same in paths. But it looks like an address, which it is
  not, and where the registry ends and the name in it begins is harder to see.
- **A field**, as in `{ name = "alice/enemies", registry = "..." }`: all that knows a mod by its name would need
  both, compiled mods too, which name components as text.
- **Leaving it to the project** to say which registry a scope is from: the same published mod would then get other dependencies in each
  project.
- **Names without a host meaning the registry that the mod is in**: it is convenient for one's own registry, but a mod would depend
  on something else once it moves from a `path` to a registry.
- **One name for only one mod in all registries**: they would have to agree on each new one.
- **A host for `rmod.io` too**: it is longer for nearly every mod, to say what goes without saying.

## Costs

- **Changing the host of a registry** does not change its mods: they keep the old name, and it needs an address in the list or in
  settings.
- **Whoever gets a domain that has run out** can publish new versions under its names. What is locked is safe, by its content hash.
- **Mods in one's own registry** have to write its host in each dependency there.

## Steps

All of it changes names or the lockfile, so it comes before the [rpaks that leave mods out](rpak-mods.md#steps) and before mods are
published in earnest: names are in what the content hash covers. In January 2027 `rmod.io` has one mod, for testing, which is
published again.

1. Names without the `@`, everywhere at once: both specifications, the crates, the registry, examples, the book and the skill.
2. Names with a host in `rmod_manifest` and `rpak_manifest`, and in both specifications.
3. `source` in the lockfile, the setting for addresses, and asking several registries in `scribe`.
4. The checks when publishing, in `rmod_registry`.
5. [GitHub](#github), which needs nothing else of this to wait for it.

## Open questions

- **Names of projects** are written [as those of mods](rpak-format.md#names), and the same rule would do for registries of rpaks. Which one
  goes without a host is to be settled with the first.
- **Checking dependencies elsewhere** when that registry does not answer: refusing is safe, but lets one that is down stop
  publishing in another.
