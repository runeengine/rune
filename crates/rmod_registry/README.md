# rmod_registry (`runeengine_rmod_registry`)

Web server for the rmod registry, where [rmod](https://github.com/runeengine/rune/tree/main/crates/rmod) packages are published, searched and
downloaded.

The API is described in [`rmod_api`](https://github.com/runeengine/rune/tree/main/crates/rmod_api). Accounts, API tokens and archive storage
come from [`registry_core`](https://github.com/runeengine/rune/tree/main/crates/registry_core), shared with [`rpak_registry`](https://github.com/runeengine/rune/tree/main/crates/rpak_registry);
this crate adds what is specific to mods: the store of mods and versions and the index that
scribe resolves against.

## Running

```sh
# Create an account and an API token. With the embedded database, do this while the server
# is stopped: only one process can open it.
cargo run -p runeengine_rmod_registry -- token create --login alice

# Serve the registry.
cargo run -p runeengine_rmod_registry -- serve --listen 127.0.0.1:8080
```

Then `scribe login --registry http://127.0.0.1:8080` saves the token for the command line, and
`scribe publish <mod directory> --registry http://127.0.0.1:8080` publishes a built mod.

| Option         | Environment variable         | Default                         |
|----------------|------------------------------|---------------------------------|
| `--db`         | `RMOD_REGISTRY_DB`           | `surrealkv://rmod-registry/db`  |
| `--namespace`  | `RMOD_REGISTRY_DB_NAMESPACE` | `rune`                          |
| `--database`   | `RMOD_REGISTRY_DB_DATABASE`  | `rmod`                          |
| `--listen`     | `RMOD_REGISTRY_LISTEN`       | `127.0.0.1:8080`                |
| `--storage`    | `RMOD_REGISTRY_STORAGE`      | `rmod-registry/archives`        |
| `--max-upload` | `RMOD_REGISTRY_MAX_UPLOAD`   | 64 MiB                          |

On `SIGTERM` or Ctrl-C the server stops accepting connections, answers the requests in
progress, then exits.

### Tokens

Besides `token create`, which makes tokens with every permission that do not expire:

```sh
# Tokens of every account, or of one with --login. Their secrets are not kept.
cargo run -p runeengine_rmod_registry -- token list

# Refuse a token from now on, such as one that leaked, by its id from the list.
cargo run -p runeengine_rmod_registry -- token revoke --login alice <id>
```

Stop the server first here too, when the database is embedded. People who sign in from a
browser can also revoke their own at `/account`.

### In a container

Images of the server, for x86-64 Linux, are published to
`ghcr.io/runeengine/rmod-registry` from `main`:

- `sha-<commit>`: built from that commit. Use this one, so that upgrades happen when you
  choose; back up `/data` before one, since the database is migrated on start.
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

The database is embedded by default (`surrealkv://<dir>`), so a self-hosted registry needs
nothing else running. Point `--db` at `ws://<host>` to use a SurrealDB server instead. The
schema is migrated on start, and versions published before content hashes get theirs,
computed from their stored archives.

Archives are stored in the `--storage` directory under their SHA-256, apart from the
database. Back up both, with the server stopped: the embedded database cannot be copied
safely while it is open.

## Rules

- Publishing needs a token whose user owns the mod (or, for a new mod, a token allowing
  `publish_new`); the publisher of a new mod becomes its owner.
- The name, version and dependencies are read from the `rmod.toml` in the archive.
  Dependencies must already be published in this registry.
- Versions are never replaced, even with other build metadata; they can only be yanked.
  Yanked versions stay in the index and can still be downloaded, so lockfiles keep working.
- Owners add and remove owners, by login, with a token allowing `change_owners`. A mod always
  keeps at least one.
- Names that differ only in `-` and `_` cannot both exist.

## Status

- Implemented: publish, download, index, mod details, search, yank and unyank, managing
  owners, `GET /api/v1/me`;
  signing in with WorkOS, GitHub or OpenID Connect and managing tokens in the browser;
  tokens for local accounts from the command line; pages for searching and browsing mods.
- Not yet: searching in descriptions, and managing owners in the browser.
