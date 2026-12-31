# rmod_registry_worker (`runeengine_rmod_registry_worker`)

The [rmod registry](https://github.com/runeengine/rune/tree/main/crates/rmod_registry) on
[Cloudflare Workers](https://developers.cloudflare.com/workers/), for the official instance. The
routes and pages are those of the server; what differs is where things are kept:

| | `rmod_registry` | this |
|---|---|---|
| Database | a SurrealDB server, or embedded SurrealDB with the feature `embedded` | a SurrealDB server over HTTPS, such as [SurrealDB Earth](https://surrealdb.com/docs/operate/instances/earth) |
| Archives | a directory | an R2 bucket |
| Accounts and scopes | its own, or those of an accounts server | those of the [accounts server](https://github.com/runeengine/rune/tree/main/crates/accounts_server_worker), another Worker of the same Cloudflare account |

To host a registry of your own, use the server: with the feature `embedded`, it needs nothing else running.

Status: a prototype, deployed to <https://rmod.io> to try it.

## Running locally

It needs Node.js, `worker-build` (`cargo install worker-build`), the Rust target
`wasm32-unknown-unknown`, and clang, for the C code of `ring`.

1. In the database, make a user for the registry:

   ```surql
   DEFINE USER registry ON DATABASE PASSWORD "..." ROLES OWNER;
   ```

2. Bring the schema up to date. The Worker does not, unlike the server:

   ```sh
   export RMOD_REGISTRY_DB=wss://<instance>.surrealdb.earth
   # As in wrangler.toml
   export RMOD_REGISTRY_DB_NAMESPACE=rune
   export RMOD_REGISTRY_DB_USERNAME=registry RMOD_REGISTRY_DB_PASSWORD=...
   cargo run -p runeengine_rmod_registry -- migrate
   ```

3. Put the settings in `.dev.vars`, which Git ignores. They are the environment variables of the
   server, though not all of them:

   ```sh
   # Instead of those from wrangler.toml
   RMOD_REGISTRY_PUBLIC_URL=http://localhost:8080
   RMOD_REGISTRY_ACCOUNTS_SERVER=http://127.0.0.1:8082
   # The one that the accounts server has for `rmod`
   RMOD_REGISTRY_ACCOUNTS_SERVER_KEY=...
   RMOD_REGISTRY_DB=https://<instance>.surrealdb.earth
   RMOD_REGISTRY_DB_USERNAME=registry
   RMOD_REGISTRY_DB_PASSWORD=...
   ```

4. Start the [accounts server](https://github.com/runeengine/rune/tree/main/crates/accounts_server_worker#running-locally)
   with `npx wrangler dev` in its directory. The two find each other. Without it, mods can only be read.
5. `npx wrangler dev`, in this directory. R2 is simulated on this machine.

Open the registry at `localhost` and the accounts server at `127.0.0.1`: cookies do not tell ports apart,
so under one host each would sign the browser out of the other.

## Deploying

By hand for now, with an API token of the account in `wrangler.toml` that may edit Workers scripts,
and Workers routes of the zone `rmod.io`. The accounts server has to be deployed first.

1. Bring the schema up to date, as in step 2 above.
2. `CLOUDFLARE_API_TOKEN=... npx wrangler deploy`, in this directory.
3. The first time, give the Worker the settings of `.dev.vars`, except the two addresses, each
   with `npx wrangler secret put <name>`. Until it has them, it answers every request with 503.

## Limits

- Archives of at most 16 MiB, expanding to at most 32 MiB: a Worker has 128 MiB of memory. The
  server takes 64 MiB and 256 MiB by default.
- Every query is an HTTP request to the database, since a Worker cannot use a connection that
  another request opened. Put the database where most of the queries come from. The first
  request that an instance of the Worker answers also signs in, for a token that the others use.
