# Writing a mod

Mods are written in Rust for now, with the library
[`rune_mod`](https://github.com/runeengine/rune/tree/main/crates/rune_mod). Besides [`rune`](installing.md), this takes [Rust](https://rustup.rs) and its target for WebAssembly
components:

```sh
rustup target add wasm32-wasip2
```

> Until the Rune runtime is 1.0.0, backward compatibility is not supported for mods either: a new
> version of the runtime may need your mod to be changed and built again.

Coding agents such as Claude Code can be given the skill
[`make-a-rune-mod`](https://github.com/runeengine/rune/tree/main/skills/make-a-rune-mod): copy its directory to where yours
looks for skills.

## Starting one

In the directory of a [project](starting-a-project.md):

```sh
rune scribe new mods/my_mod
```

It makes a mod that logs a message and spawns an entity when it is loaded:

- `rmod.toml`, which describes the mod: its name, its version and the Rune versions it works with.
  Its first line, `#:schema`, lets text editors with support for TOML, such as Taplo (Even Better TOML) and Tombi,
  complete and check it. To have that in another `rmod.toml`, copy the line.
- `Cargo.toml` and `src/lib.rs`, the crate it is built from.

The mod is named as its directory, or by `--name`. Names have only lowercase letters, digits, `_`
and `-`. To start a mod in a directory that is there, use `rune scribe init` in it: it keeps the
files that are there.

## Building and running it

Name the mod in the project's `rune.toml`, and run the project:

```toml
[mods]
my_mod = { path = "mods/my_mod" }
```

```sh
rune run
```

`rune run` builds the crate and puts the component where `rmod.toml` says,
`mods/my_mod/my_mod.wasm`. After a change, just run the project again. `rune pack` builds mods
too. The version in `Cargo.toml` has to be the one in `rmod.toml`, or be left out.

[`rune check`](running-a-project.md#checking-a-project) builds them as well, and says what is wrong with the project without
starting it.

With `--no-build`, they use the component that is there. To only build the mod:

```sh
rune scribe build mods/my_mod
```

To write the version only once, have `rmod.toml` take it from `Cargo.toml`, or from a
`package.json`. Mods are published with the version itself:

```toml
[mod]
version = { from = "Cargo.toml" }
```

If the mod does not work with the Rune versions of the project, `rune run` says so: `rune` in
`[compat]` of the project's `rune.toml` and of the mod's `rmod.toml` have to agree.

## Systems, components and resources

A mod is made of systems: functions that run when the mod is loaded, or in every frame. `setup` says which there are
and when they run. What a function takes says what it needs:

```rust
use rune_mod::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Enemy {
    /// A second.
    speed: f32,
}

impl Component for Enemy {
    const NAME: &'static str = "rmod:component/my_mod/enemy";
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

- **`Commands`** spawn and change entities, once the system has run.
- **`Query`** goes through the entities that have some components: `Ref` to read one, `Mut` to change it too, and
  `Entity` for the entity itself. A second type narrows it down, such as `Query<Ref<Enemy>, Without<Transform>>`.
- **`Res<Time>`** is the time in seconds. What moves by its `delta` is as fast at any frame rate.
- **Nothing in memory stays** from one run to the next, not even a `static`. Keep it in components, or in a
  [resource](#keeping-something).
- **Systems run in any order** in a frame, unless they are chained: `(walk, attack).chain()`.

The name of a component says whose it is. `Transform` comes with the library, and every runtime has it. Your own are
called `rmod:component/<name of the mod>/<component>`. Those of Bevy are `rune:bevy/` and the path of the type. A mod
with such a one runs only with Rune, and may have to change with Bevy.

### Keeping something

What there is one of, such as a score, goes in a resource:

```rust
#[derive(Serialize, Deserialize)]
struct Score(u32);

impl Resource for Score {
    const NAME: &'static str = "rmod:resource/my_mod/score";
}

fn start(commands: Commands, score: Option<Res<Score>>) {
    if score.is_none() {
        commands.insert_resource(Score(0));
    }
}

fn count(mut score: ResMut<Score>) {
    score.0 += 1;
}
```

- **`Res`** reads it, and `ResMut` changes it too. Without the resource, the system is not run, unless it takes an
  `Option` of it as `start` does.
- **`commands.insert_resource`** makes it, or replaces it, once the system has run.
  `commands.remove_resource::<Score>()` takes it away.
- **Other mods can use it** too, by its name. So `start` only makes it if it is not there.

### Telling what happened

Systems tell each other what happened by events, also those of other mods, which need not know who listens:

```rust
#[derive(Serialize, Deserialize)]
struct Hit {
    points: u32,
}

impl Event for Hit {
    const NAME: &'static str = "rmod:event/my_mod/hit";
}

fn attack(enemies: Query<Entity, With<Enemy>>, hits: EventWriter<Hit>) {
    for enemy in enemies {
        hits.write_about(&enemy, Hit { points: 1 });
    }
}

fn count_hits(hits: EventReader<Hit>, mut score: ResMut<Score>) {
    for (_enemy, hit) in hits.read() {
        score.0 += hit.points;
    }
}
```

- **Each system that reads** gets each event once, in the same frame if it runs later, and else in the next.
- **Read them in every run.** Those that a system does not read are gone after about two frames. A system that is not
  run, since a resource is not there, reads none.
- **What is still true later**, such as that a door is open, belongs in a component or a resource: a mod that is loaded
  later does not get the events from before.

## What it needs to run

A mod that draws is of no use where nothing is drawn, as with `rune run --minimal`, which has no window. Say in `rmod.toml`
what your mod cannot do without:

```toml
[runtime.rune]
requires = ["render2d", "input"]
```

| Name | For |
|---|---|
| `render2d` | Sprites, `Text2d` and the 2D camera |
| `render3d` | Meshes, lights and the 3D camera |
| `render` | What both share. It comes with either |
| `ui` | Bevy's UI. `render2d` comes with it |
| `window` | A window |
| `input` | Keyboard, mouse, touch and gamepads |
| `audio` | Sound |

If any of it is missing, `rune run` says which mod requires what, and starts nothing. Without the list, the mod runs all
the same, and mostly nobody is told why nothing is seen. Leave out what only the mods that yours uses need: they say so
themselves.

`rune scribe publish` warns if your mod names components of Bevy that belong to something it does not require.

## Using other mods

A mod that needs others names them in `rmod.toml`, with the versions that will do:

```toml
[dependencies]
pathfinding = "@bob/pathfinding@1.2"
```

A project with your mod then has them too. It has only one version of each, for all mods that need it, so
allow as many versions as work.

## Taking a config

What a project may choose, such as a text or a speed, does not have to be in the code. Describe it in
a [JSON Schema](https://json-schema.org), here `config.schema.json`, and name that in `rmod.toml`:

```toml
[config]
schema = "config.schema.json"
```

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "properties": {
    "speed": { "type": "number", "description": "Radians every second", "default": 1 }
  },
  "additionalProperties": false
}
```

The project then [writes the values](running-a-project.md#configs-of-mods), which are checked by the
schema. A system takes them as a `Config`:

```rust
#[derive(serde::Deserialize)]
#[serde(default)]
struct Settings {
    speed: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { speed: 1.0 }
    }
}

fn spin(settings: Config<Settings>, time: Res<Time>, transforms: Query<Mut<Transform>>) {
    for mut transform in transforms {
        transform.rotate_z(settings.speed * time.delta);
    }
}
```

- Values that the project leaves out are missing, even those with a `default` in the schema. That is
  only for people to read, so the mod has to have the same.
- In `setup`, `config::<Settings>()` gives the same. So a mod can leave out a system that is turned off.
- A system that takes a large config in every frame reads all of it each time. Read such a one once, in
  `Schedule::Startup`, and keep what you need in a resource.

### What only the project may decide

Mods that depend on yours can [write values in its config](#configuring-the-mods-you-use). Where that is not for them
to choose, such as the address of a server, say so in the schema:

```json
"server_url": { "type": "string", "x-rmod-project-only": true }
```

They can still pass on an item of their own config, which the project writes. If they decide the value themselves,
`rune scribe publish`, `rune scribe install`, `rune run` and `rune pack` refuse it. At a table, it holds for all in
it. It can only be at an item that `properties` leads to, not in `$defs`, a list or `anyOf`. Adding it to an item that
is published already is a breaking change.

### A schema from your code

The schema can be made of the struct that reads the config, with [schemars](https://graham.cool/schemars/).
Put the struct in a file of its own, `src/config.rs`, and add `schemars` and `serde_json` to the
dependencies:

```rust
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Radians every second
    #[schemars(range(min = -20, max = 20))]
    pub speed: f64,
}
```

Then print its schema in `examples/config_schema.rs`:

```rust
#[path = "../src/config.rs"]
#[allow(dead_code)]
mod config;

fn main() {
    let schema = schemars::schema_for!(config::Config);
    println!("{}", serde_json::to_string_pretty(&schema).unwrap());
}
```

`rune scribe build`, and `rune run` for a mod of the project, now write the file that `[config]` names. Commit it
with the mod. For an asset, as below, put `#[schemars(extend("x-rmod-asset" = "image"))]` before the field.

### Assets

A mod has no assets of its own, but the project can choose one for it. Say in the schema that a string is
the path of an image:

```json
"image": { "type": "string", "x-rmod-asset": "image" }
```

`rune run` and `rune pack` then check that the file is there. `"file"` in place of `"image"` takes any
file. In a component of Bevy, an asset is its path, so this shows the image:

```rust
#[derive(serde::Serialize)]
struct Sprite {
    image: Asset,
}

#[derive(serde::Serialize)]
enum Asset {
    Path(String),
}

impl Component for Sprite {
    const NAME: &'static str = "rune:bevy/bevy_sprite::sprite::Sprite";
}

fn show(commands: Commands, settings: Config<Settings>) {
    let image = Asset::Path(settings.image.clone());
    commands.spawn(Sprite { image });
}
```

This needs `render2d` in [`requires`](#what-it-needs-to-run). Fonts cannot be used
like this yet.

PNG and JPEG are images for every runtime. Rune also takes BMP, GIF and WebP.

### Reading a file

What is in a file of the project, such as a level, is read in two steps, since loading takes time:

```rust
fn read_level(level: Option<Res<Level>>, settings: Config<Settings>, commands: Commands) {
    if level.is_some() {
        return;
    }
    match assets::load(&settings.level, assets::Kind::File) {
        assets::State::Loading => {}
        assets::State::Loaded => {
            let bytes = assets::read(&settings.level).unwrap();
            commands.insert_resource(Level::parse(&bytes));
            assets::unload(&settings.level, assets::Kind::File);
        }
        assets::State::Failed(error) => eprintln!("cannot read the level: {error}"),
    }
}
```

- **`assets::load`** can be called in every frame. Only the first call starts it, and each says how far it is.
- **`assets::read`** copies the whole file, so read it once and keep what you need, here in the resource `Level`.
- **`assets::Kind::Image`** loads an image ahead, so that it is there at once when a component names it. It stays
  loaded until `assets::unload`.

## Components to place

A config is one for the whole project. What can differ from one entity to the next goes in a component, which projects
[place in a scene](placing.md). Name each in `rmod.toml`, with a JSON Schema as that of a config:

```toml
[components.enemy]
schema = "enemy.schema.json"
```

Entities have it under the name of a component of yours, with `name` in `rmod.toml` and the name here:

```rust
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Enemy {
    /// To the right, in a second
    speed: f32,
}

impl Component for Enemy {
    const NAME: &'static str = "rmod:component/my_mod/enemy";
}

fn show(new: Query<Entity, (With<Enemy>, Without<Sprite>)>, commands: Commands, settings: Config<Settings>) {
    for enemy in new {
        let image = Asset::Path(settings.image.clone());
        commands.entity(&enemy).insert(Sprite { image });
    }
}

fn walk(enemies: Query<(Mut<Transform>, Ref<Enemy>)>, time: Res<Time>) {
    for (mut transform, enemy) in enemies {
        transform.position[0] += enemy.speed * time.delta;
    }
}
```

- The project says where an enemy is and how fast. All else that it needs, such as a `Sprite`, your mod gives it.
- Do that in `Update`, for those that are `Without` it, and not in `Startup`: entities can come later too.
- As in a config, values that the project leaves out are missing, so `Enemy` needs the same defaults as the schema says.
- Mods can spawn entities with the component too, also those of other mods. `rune` does not check what they write.
- Taking a component away, or a value from it, is a breaking change. Name only those that are for others.

### Signals and actions

Projects can [join](placing.md#when-something-happens) what happens to your component to what others can do, without
your mods knowing each other. Name the signals that it gives, and the actions that it can be told to do:

```toml
[components.enemy]
schema = "enemy.schema.json"
signals.died = { description = "It has no life left" }
actions.stop = {}
```

Both are [events](#telling-what-happened) about an entity, under these names, with an empty object as their value:

```rust
#[derive(Serialize)]
struct Died {}

impl Event for Died {
    const NAME: &'static str = "rmod:signal/my_mod/enemy/died";
}

#[derive(Deserialize)]
struct Stop {}

impl Event for Stop {
    const NAME: &'static str = "rmod:action/my_mod/enemy/stop";
}

fn die(enemies: Query<(Entity, Ref<Life>)>, died: EventWriter<Died>, commands: Commands) {
    for (enemy, life) in enemies {
        if life.0 == 0 {
            died.write_about(&enemy, Died {});
            commands.entity(&enemy).despawn();
        }
    }
}

fn stop(stop: EventReader<Stop>, enemies: Query<Mut<Enemy>>) {
    for (entity, Stop {}) in stop.read() {
        if let Some(mut enemy) = entity.and_then(|entity| enemies.get(&entity)) {
            enemy.speed = 0.0;
        }
    }
}
```

What is not for one entity, such as to add to a score, is an action of the mod itself. It is declared as `[actions.add]`,
and its event, `rmod:action/my_mod/add`, is about no entity:

```rust
fn add(add: EventReader<Add>, mut score: ResMut<Score>) {
    score.0 += add.read().count() as u32;
}
```

- **Write signals with `write_about`.** One that does not say which entity it is about leads to nothing.
- **`get` of a query** gives what the entity has, or `None` if it does not fit or is gone.
- **An action comes one frame after the signal**, also if the entity that gave it is gone by then.
- Taking a signal or an action away is a breaking change, as for a component.

### Schemas of components from your code

To make the schemas of structs, [as for a config](#a-schema-from-your-code), put those in `src/components.rs`, and
print all in `examples/component_schemas.rs`, by the names of the components. The files that `rmod.toml` names are written in the
same way:

```rust
#[path = "../src/components.rs"]
#[allow(dead_code)]
mod components;

fn main() {
    let schemas = serde_json::json!({
        "enemy": schemars::schema_for!(components::Enemy),
    });
    println!("{schemas:#}");
}
```

## Scenes

A mod can show [scenes of the project](placing.md#scenes-in-scenes) too, by the component `rune:scene`. An entity with it
has what is in the scene as children:

```rust
#[derive(Serialize, Deserialize)]
struct Scene {
    name: String,
}

impl Component for Scene {
    const NAME: &'static str = "rune:scene";
}

fn start(commands: Commands) {
    commands.spawn(Scene { name: "level_1".to_owned() });
}
```

To go to the next level, write another name to the component. What the last scene placed goes, and the next one's comes
in the same frame:

```rust
fn next_level(levels: Query<Mut<Scene>>) {
    for mut level in levels {
        level.name = "level_2".to_owned();
    }
}
```

- The project can place that entity itself, with `scene = "level_1"`. Your mod finds it in the same way.
- Writing the same name again changes nothing. To start a level over, despawn the entity and spawn a new one.
- Despawning it, or removing the component, takes what the scene placed away.
- A scene that the project does not have is an error in the log, and nothing is placed. Take the names in
  [your config](#taking-a-config) rather than in your code, so that the project can call its scenes as it likes.

[`hello_web`](https://github.com/runeengine/rune/tree/main/examples/projects/hello_web) has a mod
with a config, an image and a component that the project places, whose signal and action its scene joins.

## Configuring the mods you use

A project with your mod should not have to know which mods yours is made of. Write what those need in your
`rmod.toml`, in a table for each:

```toml
[dependencies.pathfinding]
package = "@bob/pathfinding"
version = "1.2"

[dependencies.pathfinding.config]      # what you decide
diagonal = false

[dependencies.pathfinding.bind]        # what the project decides, in the config of your mod
max_paths = "path_limit"               # its `max_paths` is your `path_limit`
smooth = true                          # its `smooth` is your `smooth`
```

- Your schema should allow no more than theirs. `scribe publish` warns of simple cases.
- What [only the project may decide](#what-only-the-project-may-decide) cannot be in `config`, only in `bind`. Mark
  your own item in the same way, so that mods that use yours leave it to the project too.
- Only one may write each item: two mods that both write `max_paths` cannot be in one project. So write only
  what you need to.
- If your mod is made for others to use, require nothing in its config, and leave to components what can
  differ from one entity to the next.
