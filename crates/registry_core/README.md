# registry_core (`runeengine_registry_core`)

Shared building blocks for the [rpak](https://github.com/runeengine/rune/tree/main/crates/rpak_registry) and [rmod](https://github.com/runeengine/rune/tree/main/crates/rmod_registry) registry
servers.

Each registry is self-contained, with its own database and storage, so that it can be hosted
on its own. Several can share the accounts and scopes of an
[accounts server](https://github.com/runeengine/rune/tree/main/crates/accounts_server), which is built on this crate too. This crate holds what every registry needs, so that each server only adds what is
specific to its package format.

- **Accounts** (`accounts`): registries do not manage passwords. People sign in with an
  identity provider and an account is tied to an `Identity`: the provider and its subject
  for the person. `AccountStore` keeps accounts. What a registry only asks about them and about
  scopes is in `AccountDirectory`, which changes nothing and may be answered by another server.
- **What a site keeps** (`site`): `SiteStore` keeps the tokens made on it, browser sessions and
  short-lived sign-in tickets; `authenticate` checks a token sent by a client.
- **Scopes** (`scopes`): what packages are named in, as in `@alice/physics`. A scope has members,
  some of them admins. `AccountStore` keeps them too, since scopes and logins share their names:
  neither can be made with one that the other has, but for a scope with its creator's own login.
  `ReservedNames` are those neither can be made with, some of which each registry chooses.
- **Signing in** (`signin`, features `signin` and `workos`): the `IdentityProvider` trait and
  three providers, all authorization code flows with PKCE where supported:
  `WorkOsProvider` (WorkOS AuthKit), `GitHubProvider`
  (a GitHub OAuth app) and `OidcProvider` (any OpenID Connect provider, from its issuer URL).
- **Pages** (`web`, feature `web`): an axum router for signing in, choosing a login the first
  time, creating and revoking API tokens, and managing scopes, which also has the API for scopes. The
  requests and answers are those of [`rmod_api`](https://github.com/runeengine/rune/tree/main/crates/rmod_api),
  and what other parts of a server's API need for them is in `api`. A registry implements `WebState`, `SignInPages` and
  `TokenPages`, and merges it.
- **Asking an accounts server** (`accounts_client`, feature `web`): `AccountsClient` is an
  `AccountDirectory` that asks one, through an `AccountsTransport`: `HttpTransport` for its address.
  A registry using it implements `SignInAtServer` instead of `SignInPages`, so that it has no way to
  make accounts or change scopes.
- **API tokens** (`auth`): random tokens, shown once and stored only as their SHA-256. They start with
  what they are for: `rmod_` or `rpak_` for a registry, `account_` to manage scopes where they are
  kept. Anything else refuses them. A token's `Grant` has this `TokenKind`, and limits it to some of
  the kind's permissions and optionally to some packages.
- **Archive storage** (`storage`): `BlobStore` keeps archives by key outside the database.
  `FsBlobStore` uses a directory, enough for a small self-hosted registry.

Stores are traits with in-memory implementations (`MemoryAccountStore`, `MemorySiteStore`,
`MemoryBlobStore`) for tests.

## Identities

So that the rmod and rpak registries (and any others) recognize the same person, the provider
part of an identity names the provider itself, never a name from a registry's configuration:

| Provider | `provider` | `subject` |
|---|---|---|
| GitHub | `github` (`github:<URL>` for GitHub Enterprise Server) | the numeric user id |
| OpenID Connect | the issuer URL, without a trailing `/` | the ID token's `sub` |
| WorkOS | `workos:<client id>`, of the WorkOS environment's default application | the user id (`user_01…`) |
| Made with `token create` | `local:<instance id>`, unique to the registry | the login |

A subject is unique only within its provider, which is why both are kept. Registries using
the same WorkOS environment, GitHub or issuer share people; staging and production WorkOS
environments do not.

The applications of a WorkOS environment share its users, but each have their own client id.
Registries may each use an application of their own, as long as those that do not use the
default one are given its client id (`WorkOsProvider::with_environment_client_id`). Signing in
fails if it is not the one WorkOS names in its access tokens.

A login is chosen in the registry the first time someone signs in (a provider's user name or
email is only suggested) and does not follow later changes at the provider.

Self-hosted registries choose their providers, or none: GitHub is never required. Accounts
made on the server (`token create`) need no provider at all.

## Sign-in pages

| Route | |
|---|---|
| `GET /login` | lists the providers (or goes straight to the only one) |
| `GET /auth/{provider}/login`, `/callback` | the authorization code flow |
| `GET`, `POST /signup` | choosing a login on the first sign-in |
| `GET /account` | the account and its tokens |
| `POST /account/tokens`, `/account/tokens/{id}/revoke` | creating (shown once) and revoking tokens |
| `GET`, `POST /account/tokens/request` | allowing a program, such as `scribe`, to have a token |
| `POST /api/v1/tokens` | the program gets the token, for the code it was sent |
| `POST /logout` | signing out, then `/` |
| `GET`, `POST /scopes` | the account's scopes, and creating one |
| `GET /scopes/{scope}` | the scope and its members |
| `POST /scopes/{scope}/members`, `/scopes/{scope}/members/remove` | adding a member or making them an admin, and removing one |

With an accounts server, `GET /login` goes there, and it sends the browser back to
`/auth/accounts/callback` with a code. `/account` and `/logout` are the same, but signing out also
ends the session at the accounts server. `/scopes` is only there.

- A program that asks for a token is sent a code on `127.0.0.1`, and no other address. The code works
  once, for a minute, with the PKCE verifier of the program. The token expires after 90 days.
- Providers send the browser back to `<public URL>/auth/<provider>/callback`; register that
  URL with the provider.
- Signing out also ends the WorkOS session, whose sign-in page belongs to the registries:
  otherwise the next sign-in would not ask who is signing in. WorkOS sends the browser back to
  `<public URL>/`; register that as a sign-out URI of the application. GitHub and OpenID
  Connect sessions are left alone, since people use them for other things too. Other
  registries stay signed in.
- The sign-in state (PKCE verifier, nonce) is kept in a ticket in the database, used once and
  valid for 15 minutes; the browser only sees a random `state`.
- A sign-in only finishes in the browser that started it, which holds a cookie for that
  `state` until then, and so does choosing a login: a link to either is refused in another
  browser, which it would sign in as someone else. Each sign-in has its own cookie, so several
  tabs can sign in at once. The browser has to start at the public URL: a sign-in started at
  another address of the registry, such as `localhost` for `127.0.0.1`, does not finish.
- A session is a random cookie (`HttpOnly`, `SameSite=Lax`, `Secure` on `https`), stored as
  its SHA-256 and valid for 30 days. Forms carry a token derived from the cookie against
  cross-site request forgery.
- OpenID Connect ID tokens come straight from the provider's token endpoint over TLS, so
  their signature is not checked (OpenID Connect Core 3.1.3.7); issuer, audience, expiry and
  nonce are.

## SurrealDB

With the `surrealdb` feature, the `surreal` module provides `SurrealAccountStore`,
`SurrealSiteStore` and schema migrations.

- Registries connect through `Surreal<Any>`, so the endpoint picks the engine at run time:
  `mem://` for tests, `surrealkv://<dir>` to embed the database (a self-hosted registry then
  needs nothing else running), or `ws://<host>` for a SurrealDB server. The registry binary
  enables the engines it supports with the `surrealdb` features `kv-mem`, `kv-surrealkv` and
  `protocol-ws`. The first two bring in all of SurrealDB (`surrealdb-core`), so `rmod_registry`
  only has them with its own feature `embedded`.
- `migrate(db, component, migrations)` applies each migration not yet recorded in the
  `_migration` table, in its own transaction with its record. A registry runs this crate's
  `MIGRATIONS` under `registry_core`, then its own under its own component name. A database
  migrated further than the running registry knows is refused, and so is one whose migrations
  have changed since, by the hash recorded with each (without comments). Migrations live in
  `src/surreal/*.surql`. Until the Rune runtime is 1.0.0, there is only the first, which is
  edited for every change to the schema: nothing is migrated, and a database made before a
  change has to be made anew. From then on, never edit one that was released: add a new one.
- Records are identified by a random `uid` field rather than by SurrealDB record ids, so ids
  stay plain strings outside the database.

SurrealDB is licensed under the Business Source License 1.1, which forbids offering it as a
database service to third parties; using it as a registry's storage is allowed.

## Status

- Implemented: tokens and grants, accounts, scopes, sessions and tickets in memory and in SurrealDB,
  migrations, sign-in with WorkOS, GitHub and OpenID Connect, the sign-in and token pages,
  blob storage in a directory or in memory.
- Not yet: object storage, more than one OpenID Connect provider from the command line,
  limiting a token to some packages from the pages, removing expired sessions in the
  background (they are refused, and tickets are removed as they are used).
