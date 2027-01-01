# rpak_saves (`runeengine_rpak_saves`)

Which game an rpak is, and so which saves it gets. It is for games that keep their saves by where they
run, as web exports of engines such as Godot, Unity or GDevelop do. The design is in
[`docs/design/web-exports.md`](https://github.com/runeengine/rune/blob/main/docs/design/web-exports.md#identity).

It neither asks the user nor knows where the saves are, so that `rune run`, in a terminal, and others
can use it alike.

## Usage

```rust
use rpak_saves::{Files, Found, Saves};

let files = Files::new(directory);
let saves = match files.find("game", &sha256)? {
    Found::Saves(saves) => saves,
    // Another file of this name was run before: is this an update of it?
    Found::Ask { last } => if user_says_yes()? { last } else { Saves::New },
};
let game = files.remember("game", &sha256, saves)?;
// Name the place of the saves after `game.hash()`.
```
