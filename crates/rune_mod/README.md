# rune_mod

Writes mods for the [Rune engine](https://github.com/runeengine/rune) in Rust. The systems of a mod are plain
functions, and what they take says what they need, as in Bevy:

```rust
use rune_mod::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Enemy {
    /// A second.
    speed: f32,
}

impl Component for Enemy {
    const NAME: &'static str = "rmod:component/@alice/enemies/enemy";
}

rune_mod::export!(setup);

fn setup(app: &mut App) {
    app.add_systems(Schedule::Startup, spawn);
    app.add_systems(Schedule::Update, walk);
}

fn spawn(commands: Commands) {
    commands.spawn((Enemy { speed: 60.0 }, Transform::default()));
}

fn walk(enemies: Query<(Mut<Transform>, Ref<Enemy>)>, time: Res<Time>) {
    for (mut transform, enemy) in enemies {
        transform.position[0] += enemy.speed * time.delta;
    }
}
```

`rune scribe new` starts a mod with it, and [Writing a mod](https://docs.runeengine.org/writing-a-mod.html) says
how to go on.

- **Values are copies.** What is behind `Ref`, `Mut`, `Res` and `ResMut` was JSON, and is the mod's own. A `Mut` or
  `ResMut` that was changed is written back when it goes out of scope.
- **Nothing in memory stays** from one run of a system to the next: each has a new instance of the mod. Keep it in
  components, or in a `Resource`, which there is one of.
- **A system that takes a `Res` or `ResMut` is not run** while there is no such resource. With `Option` around it, it
  is.
- **`EventWriter` and `EventReader`** tell other systems what happened, also those of other mods. Each that reads gets
  each event once.
- **Systems cannot capture anything.** The compiler refuses closures that do.

It is made for the interface `rmod:api`, in `wit`, which `rune_mod::api` has as it is. A new version of that is a
breaking change of this crate. A mod runs with the runtimes that have the same version of it.
