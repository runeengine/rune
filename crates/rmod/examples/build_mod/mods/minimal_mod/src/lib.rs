//! Minimal Rune mod built with [wasvy](https://github.com/wasvy-org/wasvy).
//!
//! Compiles to a wasm component that logs a message and spawns an empty entity when it is
//! loaded. Build it with the `build_mod` example of the `rmod` crate:
//!
//! ```sh
//! cargo run -p runeengine_rmod --example build_mod -- minimal_mod
//! ```

wit_bindgen::generate!({
    path: "wit",
    world: "rune:minimal-mod/minimal-mod",
    generate_all,
});

// `App` and `Commands` are brought into scope by the `use` and `include` in `world.wit`.
use wasvy::ecs::app::{Schedule, System};

struct MinimalMod;

impl Guest for MinimalMod {
    fn setup(app: App) {
        // The name must match the function exported in `world.wit`.
        let hello = System::new("hello");
        hello.add_commands();
        app.add_systems(&Schedule::ModStartup, &[&hello]);
    }

    fn hello(commands: Commands) {
        println!("Hello from minimal_mod!");
        commands.spawn_empty();
    }
}

export!(MinimalMod);
