# rmod_registry_worker (`runeengine_rmod_registry_worker`)

The [rmod registry](https://github.com/runeengine/rune/tree/main/crates/rmod_registry) on
[Cloudflare Workers](https://developers.cloudflare.com/workers/), for the official instance. The
routes and pages are those of the server; what differs is where things are kept:

| | `rmod_registry` | this |
|---|---|---|
| Database | a SurrealDB server, or embedded SurrealDB with the feature `embedded` | a SurrealDB server over HTTPS, such as [SurrealDB Earth](https://surrealdb.com/docs/operate/instances/earth) |
| Archives | a directory | an R2 bucket |

To host a registry of your own, use the server: with the feature `embedded`, it needs nothing else running.

Status: a prototype, which only runs locally.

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
   export RMOD_REGISTRY_DB_USERNAME=registry RMOD_REGISTRY_DB_PASSWORD=...
   cargo run -p runeengine_rmod_registry -- migrate
   ```

3. Put the settings in `.dev.vars`, which Git ignores. They are the environment variables of the
   server, though not all of them:

   ```sh
   RMOD_REGISTRY_DB=https://<instance>.surrealdb.earth
   RMOD_REGISTRY_DB_USERNAME=registry
   RMOD_REGISTRY_DB_PASSWORD=...
   # Optional
   RMOD_REGISTRY_WORKOS_CLIENT_ID=client_...
   RMOD_REGISTRY_WORKOS_API_KEY=...
   ```

4. `npx wrangler dev`, in this directory. R2 is simulated on this machine.

## Limits

- Archives of at most 16 MiB, expanding to at most 32 MiB: a Worker has 128 MiB of memory. The
  server takes 64 MiB and 256 MiB by default.
- Every query is an HTTP request to the database, since a Worker cannot use a connection that
  another request opened. Put the database where most of the queries come from. The first
  request that an instance of the Worker answers also signs in, for a token that the others use.
- Signing in with GitHub directly or with another OpenID Connect provider is not set up here.
