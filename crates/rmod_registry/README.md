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
scribe login                   # save the token
scribe scope create @alice     # once: mods are named in a scope
scribe publish <mod directory> # publish a built mod, such as `@alice/physics`
```

| Option         | Environment variable         | Default                         |
|----------------|------------------------------|---------------------------------|
| `--db`         | `RMOD_REGISTRY_DB`           | `surrealkv://rmod-registry/db` with the feature `embedded`, otherwise required |
| `--namespace`  | `RMOD_REGISTRY_DB_NAMESPACE` | `rune`                          |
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

- In every registry: `rune`, `runeengine`, `rune-engine`, `rpak`, `rpaks`, `rmod`, `rmods`,
  `scribe`.
- Unless `--reserved-names` gives others, separated by commas: `mod`, `mods`, `official`, `std`,
  `core`, `admin`, `support`, `security`, `staff`, `system`, `root`, `bevy`, `wasvy`, `example`,
  `test`, `local`.

The option replaces the second list: `--reserved-names admin,root` frees `@core` and `@test`, and
`--reserved-names ""` all of it. `token create` takes it too, so prefer the environment variable.
Accounts and scopes made before a name was reserved are kept.

### Tokens

Besides `token create`, which makes tokens with every permission that do not expire:

```sh
# Tokens of every account, or of one with --login. Their secrets are not kept.
cargo run -p runeengine_rmod_registry --features embedded -- token list

# Refuse a token from now on, such as one that leaked, by its id from the list.
cargo run -p runeengine_rmod_registry --features embedded -- token revoke --login alice <id>
```

Stop the server first here too, when the database is embedded. People who sign in from a
browser can also revoke their own at `/account`.

### In a container

Images of the server, for x86-64 Linux, are published to
`ghcr.io/runeengine/rmod-registry` from `main`:

- `sha-<commit>`: built from that commit. Use this one, so that upgrades happen when you
  choose; back up `/data` before one. Until the registry is 1.0.0, one that changes the
  database's schema needs a new `/data`.
- `edge`: the newest.

```sh
image=ghcr.io/runeengine/rmod-registry:edge

# Create an account and an API token, while the server is stopped.
docker run --rm -v rmod-registry:/data $image token create --login alice

# Serve the registry.
docker run -d --name rmod-registry --restart unless-stopped --stop-timeout 60 \
    -v rmod-registry:/data -p 127.0.0.1:8080:8080 \
    -e RMOD_REGISTRY_PUBLIC_URL=https://mods.example.com \
    $image
```

To build it instead, from the root of the repository (needed on Arm):

```sh
docker build -f crates/rmod_registry/Dockerfile -t rmod-registry .
```

- The database and the archives are in `/data`: keep it in a volume. A host directory mounted
  there instead must be writable by the user the server runs as, 65532.
- The server speaks plain HTTP. Put a reverse proxy that serves HTTPS in front of it, and set
  `RMOD_REGISTRY_PUBLIC_URL` to the address browsers use.
- `--stop-timeout` is how long requests in progress, such as uploads, have to finish before
  Docker kills the server: 10 seconds by default.
- The other [commands for tokens](#tokens) run the same way as `token create`.
- Run a single container: only one process can open the embedded database.

[`compose`](https://github.com/runeengine/rune/tree/main/crates/rmod_registry/compose) has an
example for Docker Compose, with HTTPS by Caddy, and how to back up, restore and upgrade.

### Signing in

People sign in at `/login` and create tokens at `/account` (see
[`registry_core`](https://github.com/runeengine/rune/tree/main/crates/registry_core) for the pages and how identities are shared between
registries). Each provider is optional; with none, accounts are made with `token create`.
Pass secrets through the environment rather than as options.

| Option | Environment variable | |
|---|---|---|
| `--public-url` | `RMOD_REGISTRY_PUBLIC_URL` | Address browsers use, such as `https://mods.example.com`. Defaults to `http://<listen>` |
| `--workos-client-id`, `--workos-api-key` | `RMOD_REGISTRY_WORKOS_CLIENT_ID`, `RMOD_REGISTRY_WORKOS_API_KEY` | WorkOS AuthKit |
| `--workos-environment-client-id` | `RMOD_REGISTRY_WORKOS_ENVIRONMENT_CLIENT_ID` | Client id of the WorkOS environment's default application, if `--workos-client-id` is another one |
| `--workos-display-name` | `RMOD_REGISTRY_WORKOS_DISPLAY_NAME` | Button text, `Rune account` by default |
| `--github-client-id`, `--github-client-secret` | `RMOD_REGISTRY_GITHUB_CLIENT_ID`, `RMOD_REGISTRY_GITHUB_CLIENT_SECRET` | A GitHub OAuth app |
| `--oidc-issuer`, `--oidc-client-id`, `--oidc-client-secret` | `RMOD_REGISTRY_OIDC_ISSUER`, … | An OpenID Connect provider |
| `--oidc-display-name` | `RMOD_REGISTRY_OIDC_DISPLAY_NAME` | Button text |

Register `<public URL>/auth/<provider>/callback` as the redirect URI with each provider:
`/auth/workos/callback`, `/auth/github/callback` or `/auth/oidc/callback`. With WorkOS, also
register `<public URL>/` as a sign-out URI: signing out ends the WorkOS session too, and comes
back there.

Built with the feature `embedded`, as the container image is, the server embeds its database by
default (`surrealkv://<dir>`), so a self-hosted registry needs nothing else running. Point `--db` at `ws://<host>` to use a SurrealDB server instead, and
`--db-username` and `--db-password` at a user of the database there
(`DEFINE USER ... ON DATABASE`). The schema is made on the first start, or by `migrate`, for the
[registry on Cloudflare Workers](https://github.com/runeengine/rune/tree/main/crates/rmod_registry_worker). Until the registry is 1.0.0, databases are not migrated: a
version that changes the schema refuses to start on an old one, and needs a new one, without
what was in the old one.

Archives are stored in the `--storage` directory under their SHA-256, apart from the
database. Back up both, with the server stopped: the embedded database cannot be copied
safely while it is open.

## Rules

- Mods are named in a scope, as `@alice/physics`. Publishing and yanking need a user who is a
  member of the scope, and a token allowing it: `publish_new` for a new mod, `publish_update` for
  a new version, or `yank`.
- A scope is created explicitly, with a token allowing `manage_scopes`, by anyone: they become its
  admin. It cannot have the login of someone else's account, nor a new account the name of a
  scope, nor either a [reserved name](#reserved-names). Scopes cannot be deleted.
- Admins of a scope also add and remove its members, by login, with a token allowing
  `manage_scopes`. A scope always keeps at least one.
- The name, version and dependencies are read from the `rmod.toml` in the archive.
  Dependencies must already be published in this registry.
- Versions are never replaced, even with other build metadata; they can only be yanked.
  Yanked versions stay in the index and can still be downloaded, so lockfiles keep working.
- Names that differ only in `-` and `_` cannot both exist in a scope.

## Status

- Implemented: publish, download, index, mod details, search, yank and unyank, managing
  scopes, `GET /api/v1/me`;
  signing in with WorkOS, GitHub or OpenID Connect and managing tokens in the browser;
  tokens for local accounts from the command line; pages for searching and browsing mods.
- Not yet: searching in descriptions, and managing scopes in the browser.
