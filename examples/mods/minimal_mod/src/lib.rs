//! Minimal Rune mod, made with [`rune_mod`](https://github.com/runeengine/rune/tree/main/crates/rune_mod).
//!
//! Compiles to a wasm component that logs a message and spawns an entity when it is loaded. In a
//! clone of Rune, build it with:
//!
//! ```sh
//! cargo xtask build-mod examples/mods/minimal_mod
//! ```

use rune_mod::prelude::*;

rune_mod::export!(setup);

fn setup(app: &mut App) {
    app.add_systems(Schedule::Startup, hello);
}

fn hello(commands: Commands) {
    println!("Hello from minimal_mod!");
    commands.spawn(Transform::default());
}
