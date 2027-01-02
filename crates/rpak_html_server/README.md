# rpak_html_server (`runeengine_rpak_html_server`)

Serves a game that an engine such as Godot, Unity or GDevelop exported for the web, on this machine and
to this machine alone. What is sent is up to
[`rpak_site`](https://github.com/runeengine/rune/tree/main/crates/rpak_site). The design is in
[`docs/design/web-exports.md`](https://github.com/runeengine/rune/blob/main/docs/design/web-exports.md).

## Usage

```rust
use rpak_html_server::{Address, Server};

// The same game is always at the same address, as browsers keep saves by address.
let address = Address::of(&sha256_of_the_game);
let server = Server::bind(&address, assets_directory, site)?
    .on_error(|e| eprintln!("error: {e}"));
println!("Open {}", server.url());
server.run();
```
