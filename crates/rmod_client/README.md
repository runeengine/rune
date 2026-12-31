# rmod_client (`runeengine_rmod_client`)

Client for the [rmod registry](https://github.com/runeengine/rune/tree/main/crates/rmod_registry) API, with the request and response types of
[`rmod_api`](https://github.com/runeengine/rune/tree/main/crates/rmod_api).

Used by [scribe](https://github.com/runeengine/rune/tree/main/crates/scribe) to read the index and download mods while installing the mods a
project's manifest declares, and to search, publish, yank and manage scopes.

```rust
use rmod_client::Client;

let client = Client::new("https://mods.example.com").with_token(token);
let published = client.publish(&archive)?;
if let Some(index) = client.index("@alice/physics")? {
    let newest = index.versions.last().unwrap();
    let archive = client.download("@alice/physics", &newest.version, &newest.checksum)?;
}
```

- Blocking (built on `ureq`): its users are command line tools that make one request at a
  time.
- Downloads are checked against the archive checksum the index lists. The content hash,
  which identifies the mod, is checked by the caller once it unpacks the archive.
- Scopes are changed at the server that keeps the registry's accounts, with a token made there:
  `Client::accounts_url` says where that is, for a client of its own. It is often the registry itself.
- Errors the registry answers carry its `ErrorBody`; `Error::code` gives the code to act on.
  A missing mod is `Ok(None)` from `index` and `details`, as is a missing scope from `scope`.

## Status

Implemented: every endpoint of `rmod_api`.
