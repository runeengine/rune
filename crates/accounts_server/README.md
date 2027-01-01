# accounts_server (`runeengine_accounts_server`)

Server that keeps the accounts, logins and scopes that several registries share, so that `@alice` is
the same person in all of them. Someone who hosts a single registry does not need it:
[registries](https://github.com/runeengine/rune/tree/main/crates/rmod_registry) keep their own
accounts unless told of an accounts server. Why it is this way is in the
[design](https://github.com/runeengine/rune/blob/main/docs/design/shared-accounts.md).

- People sign in here with an identity provider, and choose a login the first time.
- They manage scopes here, in the browser or with `scribe scope`.
- Sites send them here to sign in, and get a one-time code for who they are.
- Registries ask it for logins, scopes and who may publish in them, with the API in
  [`accounts_api`](https://github.com/runeengine/rune/tree/main/crates/accounts_api). They cannot
  change anything.

The pages to sign in and to manage scopes, the identity providers and the database come from
[`registry_core`](https://github.com/runeengine/rune/tree/main/crates/registry_core).

## Running

Give each site a name and a random key, of at least 32 characters, such as from `openssl rand -hex 32`:

```sh
export ACCOUNTS_SERVER_SITES=rmod=https://mods.example.com,rpak=https://rpaks.example.com
export ACCOUNTS_SERVER_SITE_KEYS=rmod=<key>,rpak=<another key>
cargo run -p runeengine_accounts_server --features embedded -- serve \
    --public-url https://accounts.example.com
```

Then tell each registry of it, with its own key:

```sh
export RMOD_REGISTRY_ACCOUNTS_SERVER_KEY=<key>
rmod_registry serve --public-url https://mods.example.com \
    --accounts-server https://accounts.example.com
```

Without the feature `embedded` the server only connects to a SurrealDB server, which `--db` has to
name.

| Option | Environment variable | Default |
|---|---|---|
| `--sites` | `ACCOUNTS_SERVER_SITES` | None: `<name>=<URL>` of each site, separated by commas |
| `--site-keys` | `ACCOUNTS_SERVER_SITE_KEYS` | None: `<name>=<key>` of each site, separated by commas |
| `--listen` | `ACCOUNTS_SERVER_LISTEN` | `127.0.0.1:8082` |
| `--public-url` | `ACCOUNTS_SERVER_PUBLIC_URL` | `http://<listen>` |
| `--site-name` | `ACCOUNTS_SERVER_SITE_NAME` | `accounts server`, in the titles of pages |
| `--reserved-names` | `ACCOUNTS_SERVER_RESERVED_NAMES` | As for the [rmod registry](https://github.com/runeengine/rune/tree/main/crates/rmod_registry#reserved-names). Add the names of your own project or company |
| `--db` | `ACCOUNTS_SERVER_DB` | `surrealkv://accounts-server/db` with the feature `embedded`, otherwise required |
| `--namespace`, `--database` | `ACCOUNTS_SERVER_DB_NAMESPACE`, `ACCOUNTS_SERVER_DB_DATABASE` | `registry`, `accounts` |
| `--db-username`, `--db-password` | `ACCOUNTS_SERVER_DB_USERNAME`, `ACCOUNTS_SERVER_DB_PASSWORD` | None |

The identity providers have the same options as those of the
[rmod registry](https://github.com/runeengine/rune/tree/main/crates/rmod_registry#signing-in), with
`ACCOUNTS_SERVER_` in the environment variables. At least one is needed for anyone to sign in.
Register `<public URL>/auth/<provider>/callback` with it and, for WorkOS, `<public URL>/` as a
sign-out URI. Nothing of the sites is registered there.

- Pass keys and other secrets through the environment, not as options, which other users of the
  machine can see.
- The database has to be its own, not that of a registry.
- `migrate` makes the database's schema without serving; `serve` does so too.
- To try it with a registry on one machine, open the two under different hosts, such as
  `http://localhost:8080` and `http://127.0.0.1:8082`, with a `--public-url` to match. Cookies do not
  tell ports apart, so under one host each would sign the browser out of the other.

## Pages for sites

| Route | |
|---|---|
| `GET /authorize?site=&state=&code_challenge=` | Signs the person in, unless they are already, and sends the browser to `<site's URL>/auth/accounts/callback?code=&state=` |
| `GET /sign-out?session=` | Ends the session here and the identity provider's, and sends the browser back to the site |

- A code works once, for one minute, for the key of its site, and with the PKCE verifier of the
  challenge. It is sent to no other address than the site's.
- Signing out needs a secret that the site got with the code, so that no other site can do it. Other
  sites stay signed in.

## Managing scopes

At `/scopes` in the browser, or with `scribe scope`, which gets its token from
the browser the first time, or takes one made at `/account`. These tokens start with `account_` and can do nothing else, and the tokens of registries cannot manage
scopes: a change to one counts in every registry. The API is that of the scopes in
[`rmod_api`](https://github.com/runeengine/rune/tree/main/crates/rmod_api). `scribe` is only told of the
registry, which says where this server is.

## Testing

`tests/sites.rs` has a browser go between this server and two registries, in one process.

## Status

- Implemented: signing in to sites, the API for registries, and managing scopes.
- The official one, <https://accounts.runeengine.org>, runs on Cloudflare Workers, from
  [`accounts_server_worker`](https://github.com/runeengine/rune/tree/main/crates/accounts_server_worker).
