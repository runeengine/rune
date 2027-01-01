# rmod_api (`runeengine_rmod_api`)

Request and response types of the [rmod registry](https://github.com/runeengine/rune/tree/main/crates/rmod_registry) HTTP API, shared by the
server and [`rmod_client`](https://github.com/runeengine/rune/tree/main/crates/rmod_client) so that both agree on the wire format.

| Method   | Path                                              | Body / response          |
|----------|---------------------------------------------------|--------------------------|
| `GET`    | `/index/@{scope}/{name}`                          | → `ModIndex`             |
| `GET`    | `/api/v1/mods?q=&page=`                           | → `SearchResults`        |
| `GET`    | `/api/v1/mods/@{scope}/{name}`                    | → `ModDetails`           |
| `PUT`    | `/api/v1/mods`                                    | archive → `Published`    |
| `GET`    | `/api/v1/mods/@{scope}/{name}/{version}/download` | → archive                |
| `PUT`    | `/api/v1/mods/@{scope}/{name}/{version}/yank`     | → `Success`              |
| `PUT`    | `/api/v1/mods/@{scope}/{name}/{version}/unyank`   | → `Success`              |
| `GET`    | `/api/v1/scopes/{scope}`                          | → `ScopeDetails`         |
| `PUT`    | `/api/v1/scopes/{scope}`                          | → `Success`              |
| `PUT`    | `/api/v1/scopes/{scope}/members`                  | `NewMembers` → `Success` |
| `DELETE` | `/api/v1/scopes/{scope}/members`                  | `Members` → `Success`    |
| `GET`    | `/api/v1/me`                                      | → `User`                 |
| `GET`    | `/api/v1/info`                                    | → `RegistryInfo`         |
| `POST`   | `/api/v1/tokens`                                  | `TokenExchange` → `NewToken` |

- Bodies are JSON, except archives, sent and received as raw bytes.
- The index lists every version of a mod with its dependencies, the runtimes it works with,
  archive checksum, content hash and yanked flag: what scribe needs to resolve. The archive
  checksum checks a download before it is unpacked; the content hash (of `rmod.toml` and the
  files it names) identifies the mod and is what lockfiles record. It is outside `/api/v1` so
  that it can also be served as static files.
- Publishing sends only the archive: the registry reads the name, version and dependencies
  from the `rmod.toml` inside it. Versions are never replaced, only yanked.
- Mods are named in a scope, as `@alice/physics`. A scope is created explicitly, by an account
  that becomes its admin. Its members publish and yank its mods, and its admins also add and
  remove members. On their own, scopes are written without the `@`.
- Reading needs no authentication; changes and `/api/v1/me`, the account of a token, need an
  API token (`Authorization: Bearer ...`).
- Changing scopes needs a token of its own, which starts with `account_`. A registry may leave its
  accounts and scopes to an accounts server, which its `RegistryInfo` names: scopes are then changed
  with the same requests there, where the registry's tokens are refused.
- A program gets a token by opening the page `/account/tokens/request` in a browser, with a
  `TokenRequest` as its query. Once the person allows it, the browser takes a code to the program, on
  `127.0.0.1`, and `/api/v1/tokens` gives it the token for the code and a PKCE verifier.
- Failures answer with `ErrorBody { code, message }`; clients act on `code`.

The `paths` module builds request paths for clients and holds the same paths as route
patterns for the server.

## Status

Implemented by `rmod_registry` and `rmod_client`, every endpoint above. `accounts_server` has those
of scopes, of tokens, and `/api/v1/me`.
