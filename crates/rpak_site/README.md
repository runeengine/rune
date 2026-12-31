# rpak_site (`runeengine_rpak_site`)

What a host of the runtime `html` promises the games it runs: which file is at which address, and the
headers it is sent with. Such a game is what an engine such as Godot, Unity or GDevelop exported for the
web, in the `assets` of a project. The design is in
[`docs/design/web-exports.md`](https://github.com/runeengine/rune/blob/main/docs/design/web-exports.md).

It has no server and reads no files, so that all hosts, `rune run` being the first, answer the same.

## Usage

```rust
use rpak_site::{Request, Settings, Site};

let settings = Settings::from_manifest(&rune_toml)?;
let site = Site::new(settings, ["index.html", "game.wasm"].map(String::from))?;

let answer = site.answer(&Request {
    method: "GET",
    target: "/game.wasm",
    service_worker: false,
});
assert_eq!(answer.status, 200);
assert_eq!(answer.file, Some("game.wasm")); // to be sent with `answer.headers`
```
