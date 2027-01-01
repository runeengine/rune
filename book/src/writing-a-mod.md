# Writing a mod

Mods are written in Rust for now, with [wasvy](https://github.com/wasvy-org/wasvy). Besides
[`rune`](installing.md), this takes [Rust](https://rustup.rs) and its target for WebAssembly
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
- `wit/world.wit`, which names the systems the mod exports, and `wit/deps`, the interfaces of
  wasvy.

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
    "speed": { "type": "number", "description": "Radians every frame", "default": 0.02 }
  },
  "additionalProperties": false
}
```

The project then [writes the values](running-a-project.md#configs-of-mods), which are checked by the
schema. The mod gets them as JSON, in a component of its own that is named after `name` in
`rmod.toml`. A system asks for it as for any other, and gets it as a `query`, which `wit/world.wit` has to
say too:

```rust
const CONFIG: &str = "rune:config/my_mod";

#[derive(serde::Deserialize)]
#[serde(default)]
struct Config {
    speed: f64,
}

impl Default for Config {
    fn default() -> Self {
        Self { speed: 0.02 }
    }
}

// In `setup`:
spin.add_query(&[QueryFor::Ref(CONFIG.to_owned())]);

// In the system, whose parameter `config` is that query:
if let Some(found) = config.iter() {
    let config: Config = serde_json::from_slice(&found.component(0).get()).unwrap();
}
```

- Values that the project leaves out are missing, even those with a `default` in the schema. That is
  only for people to read, so the mod has to have the same.
- `setup` cannot read the config, only systems can.
- A system that asks for a large config in every frame reads all of it each time. Read such a one once, in
  `ModStartup`.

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
    /// Radians every frame
    #[schemars(range(min = -3, max = 3))]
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
with the mod. For an asset, as below, put `#[schemars(extend("x-rune-asset" = "image"))]` before the field.

### Assets

A mod has no assets of its own, but the project can choose one for it. Say in the schema that a string is
the path of an image:

```json
"image": { "type": "string", "x-rune-asset": "image" }
```

`rune run` and `rune pack` then check that the file is there. `"file"` in place of `"image"` takes any
file. In a component, an asset is its path, so this shows the image:

```rust
let sprite = serde_json::json!({ "image": { "Path": config.image } });
commands.spawn(&[("bevy_sprite::sprite::Sprite".to_owned(), serde_json::to_vec(&sprite).unwrap())]);
```

This needs `render2d` in [`requires`](#what-it-needs-to-run). Fonts cannot be used
like this yet.

## Components to place

A config is one for the whole project. What can differ from one entity to the next goes in a component, which projects
[place in a scene](placing.md). Name each in `rmod.toml`, with a JSON Schema as that of a config:

```toml
[components.enemy]
schema = "enemy.schema.json"
```

Entities have it as JSON, in a component that is named after `name` in `rmod.toml` and the name here. Systems find
them by it, here `show` and `walk`, which `wit/world.wit` has to export:

```rust
const ENEMY: &str = "rune:component/my_mod/enemy";
const SPRITE: &str = "bevy_sprite::sprite::Sprite";
const TRANSFORM: &str = "bevy_transform::components::transform::Transform";

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Enemy {
    /// To the right, every frame
    speed: f64,
}

// In `setup`:
let show = System::new("show");
show.add_commands();
show.add_query(&[QueryFor::Ref(ENEMY.to_owned()), QueryFor::Without(SPRITE.to_owned())]);
let walk = System::new("walk");
walk.add_query(&[QueryFor::Mut(TRANSFORM.to_owned()), QueryFor::Ref(ENEMY.to_owned())]);
app.add_systems(&Schedule::Update, &[&show, &walk]);

// The systems:
fn show(commands: Commands, new: Query) {
    while let Some(found) = new.iter() {
        let sprite = serde_json::json!({ "custom_size": [20, 20] });
        let sprite = (SPRITE.to_owned(), serde_json::to_vec(&sprite).unwrap());
        commands.entity(&found.entity()).insert(&[sprite]);
    }
}

fn walk(enemies: Query) {
    while let Some(found) = enemies.iter() {
        let enemy: Enemy = serde_json::from_slice(&found.component(1).get()).unwrap();
        let transform = found.component(0);
        let mut value: serde_json::Value = serde_json::from_slice(&transform.get()).unwrap();
        let x = value["translation"][0].as_f64().unwrap();
        value["translation"][0] = (x + enemy.speed).into();
        transform.set(&serde_json::to_vec(&value).unwrap());
    }
}
```

- The project says where an enemy is and how fast. All else that it needs, such as a `Sprite`, your mod gives it.
- Do that in `Update`, for those that are `Without` it, and not in `ModStartup`: entities can come later too.
- As in a config, values that the project leaves out are missing, so `Enemy` needs the same defaults as the schema says.
- Mods can spawn entities with the component too, also those of other mods. `rune` does not check what they write.
- Taking a component away, or a value from it, is a breaking change. Name only those that are for others.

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
const SCENE: &str = "rune:scene";

let level = serde_json::json!({ "name": "level_1" });
commands.spawn(&[(SCENE.to_owned(), serde_json::to_vec(&level).unwrap())]);
```

To go to the next level, write another name to the component. What the last scene placed goes, and the next one's comes
in the same frame. Here `levels` is a query for `QueryFor::Mut(SCENE.to_owned())`:

```rust
if let Some(found) = levels.iter() {
    let level = serde_json::json!({ "name": "level_2" });
    found.component(0).set(&serde_json::to_vec(&level).unwrap());
}
```

- The project can place that entity itself, with `scene = "level_1"`. Your mod finds it in the same way.
- Writing the same name again changes nothing. To start a level over, despawn the entity and spawn a new one.
- Despawning it, or removing the component, takes what the scene placed away.
- A scene that the project does not have is an error in the log, and nothing is placed. Take the names in
  [your config](#taking-a-config) rather than in your code, so that the project can call its scenes as it likes.

[`hello_web`](https://github.com/runeengine/rune/tree/main/examples/projects/hello_web) has a mod
with a config, an image and a component that the project places.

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
