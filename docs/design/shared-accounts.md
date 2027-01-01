# One set of accounts for the official services

Status: decided and done, in the [order of work](#order-of-work) below. rmod.io has worked
this way since 2027-01-01. The official rmod and rpak registries, and services added later,
share accounts, logins and scopes by asking an accounts server, which alone has them in its database.
Someone who hosts a registry can still run it as one server with one database.

This replaces the decision to have both registries use one database, which is now under
[Instead of it](#instead-of-it).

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

This is about the official services, which people take for one. A registry that someone else runs is
another place, where the same name may well be someone else. More official services are to come, such
as a registry of assets, and some will not be registries at all.

## Decision

| | Has in its database |
|---|---|
| The accounts server | Accounts, logins, scopes and their members, and its own sessions and tokens |
| Each registry | Its packages, its API tokens, and the sessions of its site |

- **Nothing but the accounts server uses its database.** Others ask it over HTTP.
- **Others refer to accounts and scopes by internal id**, never by login or name alone.
- **WorkOS only says who someone is.** Logins are kept by the accounts server.
- **Registries can read, not write.** None can make an account or change a scope, so that breaking
  into one does not give away the names in the others.

It has to be so before the official registries open. Joining accounts later would mean renaming
people who have the same login, and published mods cannot be renamed.

## What the code allows already

- `PackageStore` is apart from `AccountStore`, their migrations are recorded apart, and no transaction
  covers both. They can be in two databases as they are.
- Logins and scopes are kept from sharing a name by the unique index of `claimed_name`. All of it
  moves to the accounts server together, so that check stays one transaction.
- Tokens, sessions, members of scopes and `published_by` refer to accounts by internal id.

### `AccountStore` is split

Implemented. `AccountStore` had accounts, scopes, tokens and
sessions in one trait. Asking another server for all of it would send every token and session there,
and let each registry sign in as anyone. It is now three:

| Trait | What it does | Implemented by |
|---|---|---|
| `AccountDirectory` | What a registry asks: the role of an account in a scope, a scope with its members, the logins of several ids | The own database, or asking the accounts server |
| `AccountStore` | Managing accounts: finding and making accounts, making scopes, changing members | The own database |
| `SiteStore` | What a site keeps: tokens, sessions, tickets | The own database |

What a registry asks is made of few, larger questions: a scope comes with the logins of its members,
and a role with the login of the account, in one request.

### Scopes get an internal id

Packages refer to their scope only by its name, as in `@alice/physics`. That is safe while both are in
one database. Apart, the accounts database could be restored to an older state, without a scope made
since. Someone else could then make `@alice` again and publish new versions of the mods in it.

So a scope gets an internal id when it is made. A registry records it with the first version of a
package, and refuses to publish or yank when the scope of that name has another id. It is there from
before anything is published, as adding it later would mean filling it in for all packages.

## Tokens belong to each registry

Each registry makes, lists and checks its own tokens, which start with `rmod_` or `rpak_` as now.
What a token allows differs by registry, so that a new one changes nothing in the accounts server,
and a leaked database or token is of one registry only.

Publishing and yanking check, in this order:

1. The token, its expiry and its permissions, in the registry's own database.
2. The role of its account in the scope, and the scope's id, in one request to the accounts server.

The answer is not cached: whoever is removed from a scope cannot publish from then on.

The cost is that someone looking for a leaked token has to look in each registry.

### Scopes are managed at the accounts server

A change to a scope counts in every registry, so a registry's token must not allow it. The permission
to manage scopes leaves the tokens of the registries. The accounts server has pages and an API for it,
and tokens of its own, which start with `account_`.

`scribe scope` calls the accounts server. The registry tells it where that is, so that people still
configure only the registry. Those who use both publishing and `scribe scope` need two tokens, which
`scribe` can get by itself.

- The registry names the accounts server at `/api/v1/info`. `scribe` sends a token there only over
  HTTPS, unless the registry itself is asked over plain HTTP.
- The API is the one registries have for scopes. What registries ask is apart from it, under
  `/api/v1/directory`, as it needs a key and has internal ids.

### `scribe` gets its tokens from the browser

`scribe login --paste` reads a token that was made on the account page. The other way, the default at a
terminal, leaves nothing to copy:

1. `scribe` listens on a free port of `127.0.0.1` and opens a page of the registry, with a `state`, a
   PKCE challenge and the permissions it asks for.
2. The person signs in there, if they are not already, and is shown what asks for the token and what
   it will allow. Nothing is made until they agree, as any program or link can open that page.
3. The registry sends the browser to that port with a code, which works once, for about a minute.
4. `scribe` exchanges the code and its PKCE verifier for the token, and saves it.

- The token is an ordinary one: it expires, after 90 days, and is listed and revoked on the account page.
- The code is sent to `127.0.0.1` only, whatever port. No other address is accepted.
- The accounts server has the same page for its `account_` tokens. `scribe scope` opens it the first
  time it needs one, so that those who never manage scopes have no such token.
- Reading a token from standard input stays, with `--paste` or without a terminal, for CI and for machines without a browser.

## Signing in to a site

Sites have different hosts and share no cookie. The accounts server hands each of them a code:

1. The site sends the browser to the accounts server, with a `state` and a PKCE challenge. The `state`
   is bound to the browser by a cookie, as in the sign-in there is now.
2. The accounts server signs the person in with WorkOS, unless they are signed in to it already. The
   first time, they choose a login there.
3. It sends the browser back with a code, only to an address registered for that site. The code works
   once, for that site, for about a minute.
4. The site exchanges the code, its PKCE verifier and its key for the account's id and login, server
   to server, and starts its own session.

- Signing in to a second site asks nothing, while the session at the accounts server lasts.
- The site gets a secret with the login, which it sends the browser back with to sign out. Nobody
  else has it, so that no other site can sign someone out with a link.
- The site keeps the login in its session, only to show it. Pages of signed-in people need no request
  for it.
- Signing out ends the session of the site, that of the accounts server and that of WorkOS. Other
  sites stay signed in, as now: signing out is about the site it is done on, and the accounts server
  does not tell the others.

## Asking the accounts server

It is plain HTTP with JSON, the same everywhere. On Cloudflare, registries call it through a
[service binding](https://developers.cloudflare.com/workers/runtime-apis/bindings/service-bindings/)
with `fetch`; elsewhere, over HTTPS.

- A service binding does not go over the public internet, and costs no further request, only the CPU
  time of both Workers. It is limited to Workers of one Cloudflare account.
- One request may invoke 32 Workers at most, one more reason for few, larger questions.
- The registry gives up after the same 5 seconds, and what is asked is the same, so that only the way there
  differs (`ServiceTransport`).
- Workers' own RPC would work on Workers only, so the native servers would need a second protocol.
- The accounts server has a public address too, for signing in. Its API for registries therefore asks
  for a key, one for each registry, also through a binding. The key allows reading, and exchanging the
  codes of that registry.

As the servers are deployed one by one, a change to this API has to work with the registries that are
running: the accounts server is deployed first, and drops the old form once no registry uses it.

### While it cannot be reached

Registries wait for it a short time only, so that a server that hangs is like one that is down.

| | What happens |
|---|---|
| Index, search and downloads | Work: they ask nothing |
| Pages and details of a mod | Work, without the logins of members and publishers |
| Listing and revoking tokens | Work, for those signed in |
| Publishing, yanking, signing in, managing scopes | Refused with 503 |

Registries do so already: the client of the accounts server answers `StoreError::Unavailable` after
5 seconds, and the publisher is optional in the API's details of a mod.

This is about the accounts server and its database only. While all databases are in one SurrealDB
instance, an outage of that instance stops everything. They can be given an instance each later, by
moving the data and changing the settings.

## Crates

| Crate | What it has |
|---|---|
| `accounts_api` | The paths of the accounts server's API, and what is sent, as `rmod_api` has for the rmod registry |
| `accounts_server` | The server: signing in, logins and scopes |
| `accounts_server_worker` | The server on Cloudflare Workers, as `rmod_registry_worker` is |
| `worker_common` | What the Workers share: their settings, and asking the accounts server through the binding |
| `registry_core` | `AccountStore` and its database, as before, and the client: an `AccountDirectory` that asks the accounts server |

`AccountStore` stays in `registry_core` because a registry hosted by itself uses it too. Once a service
that is not a registry needs accounts, what is about them moves to a crate of its own.

## Names

One SurrealDB namespace, `rune`, has a database for each service: `accounts`, `rmod`, `rpak`, and
those to come. It is not called `registry`, as not all of them will be registries. Each server signs
in as a user of its own database only.

The accounts server is at `accounts.runeengine.org`.

**The word `rune` is a setting, not in the code.** The servers can be hosted by anyone:

- The namespace is set with `RMOD_REGISTRY_DB_NAMESPACE` and its like. The default stays `registry`;
  `rune` is only in the configuration of the official servers. The accounts server gets such a setting
  too.
- Reserved names had `rune`, `runeengine` and other names of this project by default. The default now
  has only general ones, such as `admin` and `official`, and the official servers are given the
  rest. Without that setting anyone could take `@rune`, so checking it is part of deploying.
- Reserved names move to the accounts server, and there is one list for all services.

## Hosting a registry

A registry that is not told of an accounts server does all of this itself, with one server and one
database, as now. Signing in is the same without the detour by a code. Managing scopes has the same
pages and API there, and `scribe scope` is told the registry's own address.

## Moving rmod.io

Done on 2027-01-01. What had been published there was for testing and was not moved, and accounts and
tokens were made again.

How to run each server is in the READMEs of
[`accounts_server_worker`](../../crates/accounts_server_worker/README.md#deploying) and
[`rmod_registry_worker`](../../crates/rmod_registry_worker/README.md#deploying). In order:

1. Make the databases `accounts` and `rmod` in the namespace `rune`, with a user each, and migrate
   them. The old database, `rmod` in `registry`, stays.
2. Make the key of the registry, with `openssl rand -hex 32`.
3. Deploy the accounts server and give it its secrets. It has to be there first: a Worker with a binding
   to one that does not exist cannot be deployed.
4. Register its callback, sign-out and sign-in addresses at WorkOS.
5. Check signing in at the accounts server, and that reserved names are refused. Nothing of rmod.io has
   changed so far.
6. Give the registry its key, `RMOD_REGISTRY_ACCOUNTS_SERVER_KEY`, and deploy it. Then set the username
   and password of the new database: the namespace changes with the deployment, so until both are done
   the registry answers with errors.
7. Check signing in, making a scope and a token, publishing, and signing out. Until this is done, going
   back is deploying the version before, with the old username and password.
8. Remove the WorkOS secrets from the registry, its old addresses at WorkOS, the old database and the
   test archives.

That mods can be read while the accounts server is unreachable is checked on a machine, with
`wrangler dev`, as both servers there are the real ones.

## Order of work

Each is a pull request:

1. This document.
2. Split `AccountStore`, with few, larger questions. Nothing works differently. Done.
3. Give scopes an internal id, and have the registry work without the accounts it asks for. Done.
4. The accounts server: its API, the client for registries, and signing in with a code. Reserved names
   move here. Done, with its Worker and the binding in step 6.
5. Manage scopes there, with `scribe scope`. Done.
6. Its Worker, the move of rmod.io, and instructions for both. Done.
7. Tokens for `scribe` from the browser. It needs nothing of the move, nor the move of it. Done.
   Both servers have to be deployed before `scribe` can use it.

The rpak registry has no publishing yet, and is made this way from the start.

## What comes with it

- **Members of a scope publish everywhere.** This is meant: a team is one team. Roles for each
  registry can be added if someone needs them.
- **One more server** to run, update and secure. Publishing needs it, and one more request.
- **Databases can disagree.** No foreign key or transaction covers them. Accounts and scopes are never
  deleted now; once they can be, registries have to stand ids that are gone, as their pages already
  do.
- **Backups are apart.** An accounts database restored to an older state lacks the newest accounts and
  scopes. Their packages stay readable, and cannot be published to by others.

## Instead of it

- **One database for the official registries**, decided before and tried in December 2026. It needs no
  further server, and a login made in one was taken in the other at once. But schema updates,
  credentials and outages of all services would be tied together: both would have to be migrated and
  deployed as one, and the credentials of one would read and write the data of the other. Each service
  added makes that worse.
- **Tokens at the accounts server.** All could be listed and revoked in one place, but it would have to
  know the permissions of every service, and each request with a token would need it.
- **Registries passing on changes to scopes.** One token would do for `scribe`, but each registry could
  then change any scope.
- **One cookie for all sites.** Their hosts share no domain.
- **Offering the login of the other registry** when signing up, without sharing anything. It helps the
  honest only: the name can still be taken.
- **Keeping the login at WorkOS**, in the user's metadata. Nothing there makes it unique, and scopes
  would need a place too.
- **One server for everything.** Services would no longer be released and hosted each on its own.
