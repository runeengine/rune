# accounts_api (`runeengine_accounts_api`)

Request and response types of the
[accounts server](https://github.com/runeengine/rune/tree/main/crates/accounts_server), shared by it and its client in
[`registry_core`](https://github.com/runeengine/rune/tree/main/crates/registry_core), so that both agree on the wire format.

What sites ask, from server to server. People manage scopes at the same server with other requests,
those about scopes in [`rmod_api`](https://github.com/runeengine/rune/tree/main/crates/rmod_api):

| Method | Path | Body / response |
|---|---|---|
| `POST` | `/api/v1/directory/logins` | `LoginsQuery` → `Logins` |
| `GET` | `/api/v1/directory/scopes/{name}` | → `ScopeAnswer` |
| `GET` | `/api/v1/directory/scopes/{name}/access?user=` | → `AccessAnswer` |
| `POST` | `/api/v1/sign-ins` | `CodeExchange` → `SignInAnswer` |

Where they send browsers:

| Path | Query |
|---|---|
| `/authorize` | `Authorize`: signs the person in, and sends the browser back to the site's `/auth/accounts/callback` with a `code` and the `state` |
| `/sign-out` | `SignOut`: signs the browser out, and sends it back to the site |

- Every request of a site has its key, as `Authorization: Bearer <key>`. A key only allows reading,
  and exchanging the codes of its site.
- What does not exist is `null` in a successful answer, so that it is told apart from asking at a
  wrong address. Failures answer with an `ErrorBody`.
- Accounts and scopes have internal ids, which are plain strings and mean nothing.
- The servers are deployed one by one: a change has to work with the registries that are running.
