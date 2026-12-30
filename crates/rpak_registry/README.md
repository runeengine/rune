# rpak_registry (`runeengine_rpak_registry`)

Web server for the rpak registry, where [rpak](https://github.com/runeengine/rune/tree/main/crates/rpak) packages are published, searched and
downloaded.

Package-agnostic parts (authentication, uploads, storage, versioning) are meant to live in
[`registry_core`](https://github.com/runeengine/rune/tree/main/crates/registry_core), shared with [`rmod_registry`](https://github.com/runeengine/rune/tree/main/crates/rmod_registry); this crate
adds what is specific to rpaks.

## Running

```sh
rpak_registry serve --public-url https://rpaks.example.com
```

It listens on `127.0.0.1:8081` by default. Every option can also be set by environment variable;
pass secrets that way rather than as options, which other users of the machine can see.

| Option | Environment variable | |
|---|---|---|
| `--listen` | `RPAK_REGISTRY_LISTEN` | Address to listen on |
| `--db` | `RPAK_REGISTRY_DB` | `surrealkv://<dir>` (embedded, `surrealkv://rpak-registry/db` by default), `ws://<host>` for a SurrealDB server, or `mem://` |
| `--namespace`, `--database` | `RPAK_REGISTRY_DB_NAMESPACE`, `RPAK_REGISTRY_DB_DATABASE` | `rune` and `rpak` by default |
| `--public-url` | `RPAK_REGISTRY_PUBLIC_URL` | Address browsers use. Defaults to `http://<listen>` |
| `--workos-client-id`, `--workos-api-key` | `RPAK_REGISTRY_WORKOS_CLIENT_ID`, `RPAK_REGISTRY_WORKOS_API_KEY` | WorkOS AuthKit |
| `--workos-environment-client-id` | `RPAK_REGISTRY_WORKOS_ENVIRONMENT_CLIENT_ID` | Client id of the WorkOS environment's default application, if `--workos-client-id` is another one |
| `--workos-display-name` | `RPAK_REGISTRY_WORKOS_DISPLAY_NAME` | Button text, `Rune account` by default |

Register `<public URL>/auth/workos/callback` as a redirect URI of the WorkOS application, and
`<public URL>/` as a sign-out URI: signing out ends the WorkOS session too, and comes back
there. People then sign in at `/login` and manage their account at `/account`; see
[`registry_core`](https://github.com/runeengine/rune/tree/main/crates/registry_core) for the
pages and how registries recognize the same person.

## Status

- Implemented: signing in with WorkOS, and managing the account and its API tokens in the
  browser.
- Not yet: publishing, searching and downloading rpaks, so API tokens have no use yet; signing
  in with GitHub or another OpenID Connect provider; making tokens on the server.
