# One set of accounts for the official registries

Status: decided that the official rmod and rpak registries share accounts, logins and scopes. How,
by using one database, has been tried but is not implemented; what is left is in
[What has to change](#what-has-to-change). Other registries stay as they are, each with its own
database.

## Problem

Each registry has its own database, and people choose a login in each the first time they sign in.
Signing in with the same WorkOS environment makes them the same person to both, but nothing makes
their login the same:

- **Passing off as someone**: `@alice` may be known for her mods, and someone else be `@alice` in
  the rpak registry. Whoever knows the one trusts the other.
- **Taking names twice**: to be safe, people would have to register in a registry they do not use.
- **Two names for one account**: the sign-in of the official ones says "Rune account" in both, then
  asks for a login in each.

Scopes have the same problem, as `@team` could belong to different people.

This is about the two official registries, which people take for one service. A registry that someone
else runs is another place, where the same name may well be someone else.

## Decision

The official registries use the same namespace and database of one SurrealDB server. They stay two
servers, each with its own address, pages, API and archives.

- `registry_core` has the accounts, tokens, scopes and sessions of both already. Its migrations are
  recorded apart from those of each registry, so one database can hold all of them.
- A login or scope made in one is taken in the other at once, by the unique indexes there are.
- Nothing changes for those who host a registry: sharing a database is possible, never needed.

It has to be so before the official registries open. Joining two databases later would mean renaming
people who have the same login, and published mods cannot be renamed.

## What was tried

In December 2026, with both registries as they were, changed in nothing. Starting them was tried with
the two servers on one SurrealDB 4.1 server, the rest in a test of both routers on one in-memory
database, with an identity provider made up for it. WorkOS and SurrealDB Earth were not part of it.

| Tried | Result |
|---|---|
| Starting one after the other, and again | Works |
| Starting both at once on an empty database | **Mostly fails**: one or both stop in 7 of 8 runs |
| Signing up in one, then signing in to the other | The same account, without being asked for a login |
| Asking for a login that is taken in the other | Refused |
| Asking for a login that is a scope made in the other | Refused |
| Using a token made in one with the other | **Worked**, even to create a scope; [refused since](#tokens-say-which-registry-they-are-for) |
| Signing out of one | Still signed in to the other |
| Sending the session cookie of one to the other | Works; browsers do not, as the hosts differ |
| Starting to sign in to one and finishing in the other | Works with the made-up provider |

When both start at once, their migrations conflict and are undone, which leaves the database as it was.
Starting both again usually works, but not always: once, three tries were not enough.

## What has to change

### Tokens say which registry they are for

Implemented, but for the last point. A token made for publishing mods would publish rpaks too, and
its owner would not be told, so `Grant` has the registry it is good for, next to its permissions and
packages:

- A token made on a registry's pages, or by its `token create`, is for that registry only.
- It starts with the name of its registry, `rmod_` or `rpak_`, so that people, and scanners that look
  for leaked ones, can tell. `rmod_rpak_` is kept for tokens for both, should they be
  [needed](#open-questions): they would be a choice when making one, and change the schema.
- `authenticate` is told which registry asks, and refuses a token for another one.
- The account page lists all tokens, with what each is for. Whoever looks for a leaked token should
  not have to look twice.
- `packages` is of that registry as well: `@alice/physics` may be both a mod and an rpak.
- Managing scopes is not divided: members added with a token of one registry can publish in both. The
  page has to say so where that permission is chosen, once there is a setting that accounts are
  shared.

### Migrations stand being run at once

`migrate` tries again when its transaction conflicts with another, after reading anew what has been
applied. That helps several servers of one registry as well. Until then, they are run once, by hand
or by one of the two, before both start.

### Both are updated together

A registry refuses a database that a newer `registry_core` has migrated, so the older of the two would
not start again.

- A release that changes the tables of `registry_core` is one for both registries.
- After 1.0.0, migrations of `registry_core` have to leave the version before working, as one registry
  is always updated first.
- A registry that does not check the schema when it starts, as on Cloudflare Workers, would go on with
  tables it does not know. Migrating and deploying both has to be one procedure there.

### The same settings

- **Reserved names** are a setting of each registry, and only the rmod registry has an option for it.
  Both need the same ones, or a name reserved in one can be taken in the other.
- **WorkOS**: both need the same environment, and `--workos-environment-client-id` where the
  application is not the default one. Otherwise, the same person has two accounts.

## What comes with it

- **Members of a scope publish in both.** This is meant: a team is one team. Roles for each registry
  can be added if someone needs them.
- **They fail together.** While the database is down, neither can be used, apart from what is cached.
- **A leak reaches further.** The credentials of one registry's server read and write the data of both.
- **Sessions stay apart.** People sign in to each site, which WorkOS makes one click while its own
  session lasts. Signing out ends that session and the one of the site, not the one of the other site.

## Instead of it

- **Offering the login of the other registry** when signing up, without sharing anything. It helps the
  honest only: the name can still be taken.
- **Keeping the login at WorkOS**, in the user's metadata. Nothing there makes it unique, and scopes
  would need a place too.
- **A server for accounts**, asked by both. It would keep the databases and credentials apart, but is
  a third service to run and secure, and names and scopes could no longer be checked in one
  transaction with the rest. It can still be made from the shared database, should there be more
  registries.
- **One server for both.** The registries would no longer be released and hosted each on its own.

## Open questions

- Are tokens for both registries needed at all, or is one for each enough?
- Should signing out of one site sign out of the other? Sessions are in the same database, so it could.
