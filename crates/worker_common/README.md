# worker_common (`runeengine_worker_common`)

What the servers of this repository share when they run on
[Cloudflare Workers](https://developers.cloudflare.com/workers/):
[`accounts_server_worker`](https://github.com/runeengine/rune/tree/main/crates/accounts_server_worker)
and [`rmod_registry_worker`](https://github.com/runeengine/rune/tree/main/crates/rmod_registry_worker).

- `Settings`: the variables and secrets of the Worker, the database they name, and WorkOS.
- `ServiceTransport`: asking the accounts server through a
  [service binding](https://developers.cloudflare.com/workers/runtime-apis/bindings/service-bindings/),
  which does not go over the public internet.
- `log`: what is logged, on the Worker's console.

It is empty when built for anything but WebAssembly.
