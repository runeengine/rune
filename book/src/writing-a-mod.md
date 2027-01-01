# Writing a mod

Mods are written in Rust for now, with [wasvy](https://github.com/wasvy-org/wasvy). Besides
[`rune`](installing.md), this takes [Rust](https://rustup.rs) and its target for WebAssembly
components:

```sh
rustup target add wasm32-wasip2
```

> Until the Rune runtime is 1.0.0, backward compatibility is not supported for mods either: a new
> version of the runtime may need your mod to be changed and built again.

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

With `--no-build`, both use the component that is there. To only build the mod:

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

The runtime has to have been built with what draws it, as those of the toolchains are. Fonts cannot be used
like this yet.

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
