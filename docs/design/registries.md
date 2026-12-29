# What the rmod registry can take from JSR

Status: ideas, none of them decided or implemented. What the registry does today is in the READMEs
of [`rmod_registry`](../../crates/rmod_registry), [`rmod_api`](../../crates/rmod_api) and
[`registry_core`](../../crates/registry_core).

[JSR](https://jsr.io) is a registry of JavaScript and TypeScript packages, made after npm had
shown for years what goes wrong with one. What is said of it here is from its
[documentation](https://jsr.io/docs), read in December 2026.

Any of this has to keep what the registry is for: anyone can host one, with nothing else running
and no account at GitHub or elsewhere. What needs an outside service is therefore optional, for each
registry to turn on.

## The same already

- **Versions are immutable**: they can be yanked, never replaced. JSR also lets a version be deleted
  within 24 hours if hardly anyone has downloaded it. Here it cannot be.
- **What is resolved against is apart from the API**: `GET /index/{name}` can be served as static
  files, as JSR's `meta.json` can be cached apart from `api.jsr.io`. Archives never change, so they
  can be kept forever; only the index, which says what is yanked, has to be asked for again.
- **Names that differ only in `-` and `_`** cannot both exist, as those that differ by a hyphen
  cannot on JSR.

## Worth taking

In the order they seem worth doing.

### Publishing from CI without a token

JSR links a package to a GitHub repository. A workflow there then publishes with the OpenID Connect
token GitHub gives each run, so there is no secret to leak or renew. Rune publishes its own crates
to crates.io in the same way (see [Publishing](toolchains.md#publishing)).

- An owner names what may publish the mod: the issuer, the repository and the workflow.
- `scribe publish` exchanges the run's token for one of the registry's that lasts minutes and can
  only publish that mod. JSR takes GitHub's token itself; exchanging it, as crates.io does, leaves
  the rest of the API with one kind of token.
- The registry checks the signature against the issuer's published keys, the audience, which has to
  be the registry itself, and the expiry. Unlike when people sign in, the token comes from the
  client, so its signature cannot be left unchecked.
- The issuer is a setting, not GitHub alone, so that a registry can accept its own CI or none.
- JSR lets a scope refuse everything but CI. An option for each mod would do the same.

### Documentation made by the registry

JSR makes a package's documentation from its source, so every package has some and it always fits
the version. A mod is a wasm component, which says itself what it imports and exports, so the
registry can do so without its source or running it:

- **What it asks of the game**: its imports. Which of them reach outside the game, such as files or
  the network, is worth showing before a mod is installed.
- **What it offers**: its exports, with their documentation where the component still has it.
- **Its README**, which archives cannot hold yet: they are only `rmod.toml` and the entry. The
  content hash covers the files of an archive, so whether a README is one of them, and changes the
  hash, has to be settled first.

Components and systems that a mod declares while it runs are not in its interface. To show those,
they would have to be written down in it or in `rmod.toml`.

Components come from anyone, so reading them needs limits, as unpacking archives has.

### Provenance

For a version published from GitHub Actions, JSR records which commit and workflow made it, in
Sigstore's public log, and shows it on the package's page.

- It follows from publishing from CI: the token already says the repository, commit and workflow.
  The registry can record and show that by itself, with no other service.
- That is only the registry's word. A signed attestation can be checked without trusting it, but
  needs Sigstore, so it would be a second step, and optional.
- It says where a mod was built, not that it is safe. The page must not suggest otherwise.

### Checking before publishing

`jsr publish --dry-run` makes every check without publishing. The registry's own checks can be
shared with `scribe publish --dry-run`, but for what only the registry knows, such as whether a name
is taken. Checks worth adding are that the entry is a component, and that the versions of Rune in
`compat.rune` have the interfaces it imports.

### Archiving

A package on JSR can be archived: it takes no new versions and is left out of searches, but can
still be downloaded. Yanking every version says something else, that they are not to be used.

### Limits for each account

JSR limits how many scopes an account has, how many packages a scope creates in a week and how often
it publishes. A public registry needs such limits against names being taken in bulk; a self-hosted
one may turn them off.

## Later, if at all

- **A score**: JSR's, for documentation, provenance and compatibility, also orders its searches.
  With few mods it says little, and authors would work for the number. Showing the facts, such as
  "has a README" or "published from CI", comes first.

## Not to take

- **Publishing source**: JSR takes TypeScript and makes JavaScript and types of it. A registry that
  compiled mods would run code of others and need toolchains for every language. Mods stay compiled,
  and the content hash stays that of what the author published.
- **Depending on one provider**: JSR publishes without a token from GitHub Actions only.

## Open questions

- **Scopes**: every package on JSR is in one (`@scope/name`), whose members publish it. Mods have
  flat names, each with its owners, as on crates.io.
  - For: good names do not run out, similar names are harder to pass off as a known mod, and a team
    is managed once rather than for each mod.
  - Against: names are longer, and names, `rune.toml`, `rmod.toml`, lockfiles, the index and its
    paths all change.
  - It is the one point here that is hard to change once others have published mods, so it should
    be decided before a public registry opens, even if the answer is no.
- **The rpak registry**: tokens from CI, provenance, archiving and limits are not about mods, and
  would go in `registry_core` for both.

## Sources

[Scopes](https://jsr.io/docs/scopes), [publishing](https://jsr.io/docs/publishing-packages),
[provenance](https://jsr.io/docs/trust), [immutability](https://jsr.io/docs/immutability),
[scoring](https://jsr.io/docs/scoring), [limits](https://jsr.io/docs/quotas-and-limits) and the
[API](https://jsr.io/docs/api) in JSR's documentation.
