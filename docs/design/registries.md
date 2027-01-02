# What the rmod registry can take from JSR

Status: [scopes](#scopes) are implemented, but for `scribe add`. The rest are ideas, none of them
decided or implemented. What the registry does today is in the READMEs of
[`rmod_registry`](../../crates/rmod_registry), [`rmod_api`](../../crates/rmod_api) and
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
- **What is resolved against is apart from the API**: `GET /index/@{scope}/{name}` can be served as
  static files, as JSR's `meta.json` can be cached apart from `api.jsr.io`. Archives never change, so
  they can be kept forever; only the index, which says what is yanked, has to be asked for again.
- **Names that differ only in `-` and `_`** cannot both exist, as those that differ by a hyphen
  cannot on JSR.

## Scopes

Implemented, but for `scribe add`. Every package on JSR is in a scope, whose members publish it.
Mods in a registry are too, instead of having flat names, each with its owners, as on crates.io:

- Good names do not run out, similar names are harder to pass off as a known mod, and a team is
  managed once rather than for each mod.
- Names get longer. Projects write them once, in `rune.toml`, and give each mod a short alias.
- It has to come before a public registry opens: published versions are never replaced, and their
  name is in the `rmod.toml` that the content hash covers. The official one is only a prototype so far.

### Names

- A mod in a registry is named `@scope/name`. Publishing one without a scope is refused.
- Mods given by `path` or added with `scribe store add` may have a bare name, as now.
- Scopes have the characters of logins: lowercase letters, digits and `-`, by the same rules
  (`scopes::is_valid_name` in `registry_core`).
- Some names are [reserved](#reserved-names).
- With more than one registry, a name is to [say which one it is from](registry-names.md), and to lose
  the `@`.

### Reserved names

In every registry, whatever its settings, since they are the names of the formats:

- `@rmod`, `@rmods`, `@rpak`, `@rpaks`

By default, for each registry to change in its settings:

- **General terms**: `@mod`, `@mods`
- **Claiming to be official**: `@official`, `@std`, `@core`
- **Claiming to run the registry**: `@admin`, `@support`, `@security`, `@staff`, `@system`, `@root`
- **Placeholders**: `@example`, `@test`, `@local`

The official registry also reserves, in its settings:

- **Rune's own products**: `@rune`, `@runeengine`, `@rune-engine`, `@scribe`
- **What Rune is built on**: `@bevy`, `@wasvy`. They are handed to those projects if they ask.

The second list can be changed because a self-hosted registry may well want `@core` or `@test` for
ordinary use.

Both lists hold for logins too: no account can be made with a reserved name.

### Who owns a scope

- A scope is created explicitly, apart from accounts.
- A scope cannot have the login of someone else's account, nor a new account the name of someone
  else's scope.
- **Members** publish and yank the mods of the scope. **Admins** also manage its members.
  A scope always keeps at least one admin.
- Mods no longer have owners of their own. Someone who is to publish one mod has to be a member of
  its scope.
- `scribe scope create`, `list`, `add` and `remove` replace `scribe owner`.

### In `rune.toml`

A key of `[mods]` is an alias, the mod's name inside the project. The value says which mod it is:

```toml
[mods]
physics = "@alice/physics@1.2"
physics2 = "@bob/physics@>=1.2, <2"
my_mod = { path = "../my_mod" }
```

- Aliases follow the rule keys have now, `[a-z0-9_-]`, so they need no quotes.
- After the leading `@`, the next `@` parts the name from the version requirement. Leaving the
  requirement out is an error.
- `physics = "1.2"` still means a mod with the bare name `physics`, from the store. Since it may be
  meant for a mod of a registry, the error when there is none says to write
  `"@scope/physics@1.2"`.
- `physics = { version = "1.2" }` still means the same as `physics = "1.2"`, but does not take
  `"@alice/physics@1.2"`: there is one way to write a mod of a registry.
- The same mod under two aliases is an error.
- `[dependencies]` in `rmod.toml` is written the same way, but for [its tables](../spec/rmod.md#dependencies), which
  can name a mod in a scope with `package`.
- `rune.lock` records the mod's own name (`@alice/physics`), not the alias. Whether a mod's
  dependencies are there is also checked by their own names, since each mod and project chooses its
  own aliases.
- Not implemented yet: `scribe add @alice/physics@1.2` uses what follows the `/` as the
  alias. If the project already has that alias, it asks for another to be given.

### In the runtime and in rpaks

The `id` a runtime is given for each mod, and the directory `mods/<name>` in an rpak, are the alias. What
those have that only other mods depend on is in [Picking them](mod-config.md#picking-them).

- **Runtimes stay as they are**, the published 0.0.2 included. It accepts only `[a-z0-9_-]` in an
  `id`, which every alias fits and `@alice/physics` would not. It uses the `id` in messages and to
  name the mod's asset source (`rmod-<id>`), and never reads `rmod.toml`, so it cannot notice that
  the mod's own name differs. This is from reading its code; it has not been run with an alias.
- **What reads projects and rpaks had to change**: `scribe` and `rpak` refused a mod whose
  `rmod.toml` has another name than its key or directory, and looked mods up in `rune.lock` by key.
  `rpak_web` passed on the name in `rmod.toml`, and now passes the alias. No release of `rune` read
  rpaks yet, so none had to be kept working with the new ones.

### Left out for now

- A registry for each scope, such as a company's own beside the public one.

## Worth taking

In the order they seem worth doing.

### Publishing from CI without a token

JSR links a package to a GitHub repository. A workflow there then publishes with the OpenID Connect
token GitHub gives each run, so there is no secret to leak or renew. Rune publishes its own crates
to crates.io in the same way (see [Publishing](toolchains.md#publishing)).

- An admin of the mod's scope names what may publish the mod: the issuer, the repository and the
  workflow.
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
- **Its README**, which archives cannot hold yet: they are only `rmod.toml` and the files it names. The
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
one may turn them off. How much an account may publish and store
is in [Storing each file once](registry-storage.md#limits-for-each-account).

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

- **The rpak registry**: tokens from CI, provenance, archiving and limits are not about mods, and
  would go in `registry_core` for both.
- Accounts and scopes of the official registries are to move to an accounts server that they share:
  see [One set of accounts](shared-accounts.md).

## Sources

[Scopes](https://jsr.io/docs/scopes), [publishing](https://jsr.io/docs/publishing-packages),
[provenance](https://jsr.io/docs/trust), [immutability](https://jsr.io/docs/immutability),
[scoring](https://jsr.io/docs/scoring), [limits](https://jsr.io/docs/quotas-and-limits) and the
[API](https://jsr.io/docs/api) in JSR's documentation.
