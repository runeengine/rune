# accounts_server_worker (`runeengine_accounts_server_worker`)

The [accounts server](https://github.com/runeengine/rune/tree/main/crates/accounts_server) on
[Cloudflare Workers](https://developers.cloudflare.com/workers/), for the official services. The routes
and pages are those of the server, and its database is on a SurrealDB server over HTTPS, such as
[SurrealDB Earth](https://surrealdb.com/docs/operate/instances/earth).

To host an accounts server of your own, use the server: with the feature `embedded`, it needs nothing
else running.

Status: a prototype, deployed to <https://accounts.runeengine.org>.

## Running locally

It needs what [`rmod_registry_worker`](https://github.com/runeengine/rune/tree/main/crates/rmod_registry_worker#running-locally)
does.

1. In the database, make a user for the server:

   ```surql
   DEFINE USER accounts ON DATABASE PASSWORD "..." ROLES OWNER;
   ```

2. Bring the schema up to date. The Worker does not, unlike the server:

   ```sh
   export ACCOUNTS_SERVER_DB=wss://<instance>.surrealdb.earth
   # As in wrangler.toml
   export ACCOUNTS_SERVER_DB_NAMESPACE=rune
   export ACCOUNTS_SERVER_DB_USERNAME=accounts ACCOUNTS_SERVER_DB_PASSWORD=...
   cargo run -p runeengine_accounts_server -- migrate
   ```

3. Put the settings in `.dev.vars`, which Git ignores. They are the environment variables of the
   server, though not all of them:

   ```sh
   # Instead of those from wrangler.toml
   ACCOUNTS_SERVER_PUBLIC_URL=http://127.0.0.1:8082
   ACCOUNTS_SERVER_SITES=rmod=http://localhost:8080
   # Of at least 32 characters, such as from `openssl rand -hex 32`
   ACCOUNTS_SERVER_SITE_KEYS=rmod=...
   ACCOUNTS_SERVER_DB=https://<instance>.surrealdb.earth
   ACCOUNTS_SERVER_DB_USERNAME=accounts
   ACCOUNTS_SERVER_DB_PASSWORD=...
   # Without these, nobody can sign in
   ACCOUNTS_SERVER_WORKOS_CLIENT_ID=client_...
   ACCOUNTS_SERVER_WORKOS_API_KEY=...
   ```

4. `npx wrangler dev`, in this directory.

## Deploying

By hand for now, with an API token of the account in `wrangler.toml` that may edit Workers scripts,
and Workers routes of the zone `runeengine.org`:

1. Bring the schema up to date, as in step 2 above.
2. `CLOUDFLARE_API_TOKEN=... npx wrangler deploy`, in this directory.
3. The first time, give the Worker the settings of `.dev.vars`, except the public URL and the sites,
   each with `npx wrangler secret put <name>`. Until it has them, it answers every request with 503.
4. The first time, register `https://accounts.runeengine.org/auth/workos/callback` as a redirect URI of
   the WorkOS application, `https://accounts.runeengine.org/` as a sign-out URI, and
   `https://accounts.runeengine.org/login` as the sign-in endpoint.

Deploy it before the registries: one with a binding to a Worker that does not exist cannot be deployed.
A new site needs its address in `wrangler.toml` and its key in `ACCOUNTS_SERVER_SITE_KEYS`, which has
the keys of all sites.

`ACCOUNTS_SERVER_RESERVED_NAMES` has to be set here, though the server has a default: without the names
of this project, anyone could take `@rune`.
