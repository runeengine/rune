# rmod_registry (`runeengine_rmod_registry`)

Web server for the rmod registry, where [rmod](https://github.com/runeengine/rune/tree/main/crates/rmod) packages are published, searched and
downloaded.

The API is described in [`rmod_api`](https://github.com/runeengine/rune/tree/main/crates/rmod_api). Accounts, API tokens and archive storage
come from [`registry_core`](https://github.com/runeengine/rune/tree/main/crates/registry_core), shared with [`rpak_registry`](https://github.com/runeengine/rune/tree/main/crates/rpak_registry);
this crate adds what is specific to mods: the store of mods and versions and the index that
scribe resolves against.

## Running

With a database embedded in the server, so that nothing else has to run:

```sh
# Create an account and an API token. With the embedded database, do this while the server
# is stopped: only one process can open it.
cargo run -p runeengine_rmod_registry --features embedded -- token create --login alice

# Serve the registry.
cargo run -p runeengine_rmod_registry --features embedded -- serve --listen 127.0.0.1:8080
```

The feature `embedded` is off by default, since it brings in all of SurrealDB, which takes long
to build. Without it, the server only connects to a SurrealDB server, which `--db` has to name:

```sh
cargo run -p runeengine_rmod_registry -- serve --db ws://127.0.0.1:8000
```

Then, from the command line:

```sh
export RUNE_REGISTRY=http://127.0.0.1:8080
scribe login --paste           # save the token, pasted here
scribe scope create @alice     # once: mods are named in a scope
scribe publish <mod directory> # publish a built mod, such as `@alice/physics`
```

| Option         | Environment variable         | Default                         |
|----------------|------------------------------|---------------------------------|
| `--db`         | `RMOD_REGISTRY_DB`           | `surrealkv://rmod-registry/db` with the feature `embedded`, otherwise required |
| `--namespace`  | `RMOD_REGISTRY_DB_NAMESPACE` | `registry`                      |
| `--database`   | `RMOD_REGISTRY_DB_DATABASE`  | `rmod`                          |
| `--db-username`, `--db-password` | `RMOD_REGISTRY_DB_USERNAME`, `RMOD_REGISTRY_DB_PASSWORD` | None, as an embedded database needs none |
| `--listen`     | `RMOD_REGISTRY_LISTEN`       | `127.0.0.1:8080`                |
| `--storage`    | `RMOD_REGISTRY_STORAGE`      | `rmod-registry/archives`        |
| `--max-upload` | `RMOD_REGISTRY_MAX_UPLOAD`   | 64 MiB                          |
| `--reserved-names` | `RMOD_REGISTRY_RESERVED_NAMES` | See [Reserved names](#reserved-names) |

On `SIGTERM` or Ctrl-C the server stops accepting connections, answers the requests in
progress, then exits.

### Reserved names

No account or scope can be made with a reserved name:

- In every registry: `rmod`, `rmods`, `rpak`, `rpaks`.
- Unless `--reserved-names` gives others, separated by commas: `mod`, `mods`, `official`, `std`,
  `core`, `admin`, `support`, `security`, `staff`, `system`, `root`, `example`, `test`, `local`.
  Add the names of your own project or company.

The option replaces the second list: `--reserved-names admin,root` frees `@core` and `@test`, and
`--reserved-names ""` all of it. `token create` takes it too, so prefer the environment variable.
Accounts and scopes made before a name was reserved are kept.

### Tokens

Tokens start with `rmod_`, and those of the rpak registry are refused, even with the same accounts.
Those that manage scopes start with `account_`, and can do nothing else. Besides `token create`, which
makes tokens with every permission that do not expire:

```sh
# A token to manage scopes.
cargo run -p runeengine_rmod_registry --features embedded -- token create --login alice --scopes

# Tokens of every account, or of one with --login. Their secrets are not kept.
cargo run -p runeengine_rmod_registry --features embedded -- token list

# Refuse a token from now on, such as one that leaked, by its id from the list.
cargo run -p runeengine_rmod_registry --features embedded -- token revoke --login alice <id>
```

Stop the server first here too, when the database is embedded. People who sign in from a
browser can also revoke their own at `/account`.

### Behind a reverse proxy

The server speaks plain HTTP. Put a reverse proxy that serves HTTPS in front of it, and set
`RMOD_REGISTRY_PUBLIC_URL` to the address browsers use.

### Signing in

`scribe login` signs people in from the browser. They can also sign in at `/login` and create tokens at
`/account` (see
[`registry_core`](https://github.com/runeengine/rune/tree/main/crates/registry_core) for the pages and how identities are shared between
registries). Each provider is optional; with none, accounts are made with `token create`.
Pass secrets through the environment rather than as options.

| Option | Environment variable | |
|---|---|---|
| `--public-url` | `RMOD_REGISTRY_PUBLIC_URL` | Address browsers use, such as `https://mods.example.com`. Defaults to `http://<listen>` |
| `--workos-client-id`, `--workos-api-key` | `RMOD_REGISTRY_WORKOS_CLIENT_ID`, `RMOD_REGISTRY_WORKOS_API_KEY` | WorkOS AuthKit |
| `--workos-environment-client-id` | `RMOD_REGISTRY_WORKOS_ENVIRONMENT_CLIENT_ID` | Client id of the WorkOS environment's default application, if `--workos-client-id` is another one |
| `--workos-display-name` | `RMOD_REGISTRY_WORKOS_DISPLAY_NAME` | Button text, `WorkOS` by default |
| `--github-client-id`, `--github-client-secret` | `RMOD_REGISTRY_GITHUB_CLIENT_ID`, `RMOD_REGISTRY_GITHUB_CLIENT_SECRET` | A GitHub OAuth app |
| `--oidc-issuer`, `--oidc-client-id`, `--oidc-client-secret` | `RMOD_REGISTRY_OIDC_ISSUER`, … | An OpenID Connect provider |
| `--oidc-display-name` | `RMOD_REGISTRY_OIDC_DISPLAY_NAME` | Button text |

Register `<public URL>/auth/<provider>/callback` as the redirect URI with each provider:
`/auth/workos/callback`, `/auth/github/callback` or `/auth/oidc/callback`. With WorkOS, also
register `<public URL>/` as a sign-out URI: signing out ends the WorkOS session too, and comes
back there.

### With an accounts server

By default a registry keeps its own accounts and scopes. Several can share those of one
[accounts server](https://github.com/runeengine/rune/tree/main/crates/accounts_server) instead, where people then sign in:

| Option | Environment variable | |
|---|---|---|
| `--accounts-server` | `RMOD_REGISTRY_ACCOUNTS_SERVER` | Its address, such as `https://accounts.example.com` |
| `--accounts-server-key` | `RMOD_REGISTRY_ACCOUNTS_SERVER_KEY` | The key it knows the registry by. Pass it through the environment |
| `--accounts-server-site` | `RMOD_REGISTRY_ACCOUNTS_SERVER_SITE` | The name it knows the registry by, `rmod` by default |

- `--public-url` has to be the address that the accounts server has for the registry.
- The identity providers, sign-out URIs and reserved names are the accounts server's. The registry's
  own providers cannot be used along with it.
- Tokens still belong to the registry, and are made and revoked at `/account`. `token` does not work.
- Scopes are managed there, with tokens made there. The registry can only read them, and tells `scribe`
  where to go.
- While the accounts server cannot be reached, mods can be browsed and downloaded, but publishing,
  yanking and signing in answer 503.
- Decide before opening the registry: accounts and scopes are not moved from one to the other.

### The database and the archives

Built with the feature `embedded`, the server embeds its database by default
(`surrealkv://<dir>`), so a self-hosted registry needs nothing else running. Point `--db` at `ws://<host>` to use a SurrealDB server instead, and
`--db-username` and `--db-password` at a user of the database there
(`DEFINE USER ... ON DATABASE`). The schema is made on the first start, or by `migrate`, for the
[registry on Cloudflare Workers](https://github.com/runeengine/rune/tree/main/crates/rmod_registry_worker). Until the Rune runtime is 1.0.0, databases are not migrated: a
version that changes the schema refuses to start on an old one, and needs a new one, without
what was in the old one.

Archives are stored in the `--storage` directory under their SHA-256, apart from the
database. Back up both, with the server stopped: the embedded database cannot be copied
safely while it is open.

## Testing

The tests that need a database (the store in SurrealDB, managing tokens and stopping the server)
embed one, so they only run with the feature `embedded`. CI does not run them:

```sh
cargo test -p runeengine_rmod_registry --features embedded
```

## Rules

- Mods are named in a scope, as `@alice/physics`. Publishing and yanking need a user who is a
  member of the scope, and a token allowing it: `publish_new` for a new mod, `publish_update` for
  a new version, or `yank`.
- A scope is created explicitly, in the browser or with a token to manage scopes, by anyone: they become its
  admin. It cannot have the login of someone else's account, nor a new account the name of a
  scope, nor either a [reserved name](#reserved-names). Scopes cannot be deleted.
- Admins of a scope also add and remove its members, by login, in the
  same ways. A scope always keeps at least one.
- The name, version and dependencies are read from the `rmod.toml` in the archive.
  Dependencies must already be published in this registry.
- The [schema](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#config-schemas) of a mod's config, if it takes one,
  is checked, and that it has what the mod passes on to others. Whether that fits their schemas is only checked by
  `scribe publish`. So are the schemas of its
  [components](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#schemas-of-components). The page of the mod
  shows what the config and the components can have, and the signals and actions of these.
- Versions are never replaced, even with other build metadata; they can only be yanked.
  Yanked versions stay in the index and can still be downloaded, so lockfiles keep working.
- Names that differ only in `-` and `_` cannot both exist in a scope.

## Status

- Implemented: publish, download, index, mod details, search, yank and unyank, managing
  scopes, `GET /api/v1/me`, `GET /api/v1/info`, `POST /api/v1/tokens`;
  signing in with WorkOS, GitHub or OpenID Connect and managing tokens and scopes in the browser;
  tokens for local accounts from the command line; pages for searching and browsing mods.
- Not yet: searching in descriptions.
