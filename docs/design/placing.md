# Placing what mods define

Status: draft design. Implemented are all of [the steps](#steps): a project places entities in scenes, with components
of its mods and of Rune, and scenes in scenes. It follows
[what a mod exposes](mod-config.md), which gives a mod one config for the whole project. This is about single
entities: "three enemies here, one of them faster", without code. Connecting them, "when the button is pressed, open
the door", is [left for later](#connecting), but what is here has to carry it.

What is said here of Bevy 0.20.1 and wasvy 0.0.11 is from reading their code, and what is
[marked so](#what-was-tried) has been run.

## In short

1. A mod names its **components** in `rmod.toml`, each with a JSON Schema.
2. A project has **scenes**, `scenes/<name>.toml`, that list entities and the values of their components.
3. `rune` checks them against the schemas before anything runs. The runtime spawns the entities of `scenes/main.toml`
   before it loads any mod.

```toml
# rmod.toml of @alice/enemies
[components.enemy]
schema = "enemy.schema.json"
```

```toml
# scenes/main.toml of the project
[[entity]]
rune.camera = {}

[[entity]]
rune.transform = { position = [0, 0] }
mods.enemies.enemy = { speed = 2 }

[[entity]]
name = "boss"
rune.transform = { position = [10, 0], scale = 2 }
mods.enemies.enemy = { speed = 5 }
```

## Why not Bevy's own format

Bevy has a notation for scenes, BSN. It would be better than one of ours if it could be used. It cannot:

- **Its files cannot be loaded.** Bevy 0.20.1 has BSN as a macro in Rust code only. Its documentation says that
  `.bsn` files are "not currently shipped". For 0.21 [the parser](https://github.com/bevyengine/bevy/pull/26043) is
  merged, and a loader is announced to follow.
- **What mods define has no Rust type.** wasvy keeps such a component as JSON, under a name. The work on the loader
  so far finds types by reflection, and nothing in it is about components without one. So most of what a scene here is
  for would likely be left out even then.
- **It is checked too late.** `rune` checks before a runtime starts, and has no Bevy in it. JSON Schema has no
  notion of the enums and tuple structs of Rust that BSN writes.

Bevy's older format, `.scn.ron`, can be loaded, but needs a Rust type for every component too.

What is taken from BSN is what it means: an entity is a list of components, and what is left out of one is as by
default. A `.bsn` in `scenes/` can be allowed next to TOML once it can hold the components of mods. Until then
nothing here gets in its way.

## Components of a mod

```toml
[components.enemy]
schema = "enemy.schema.json"
```

- **The key** is a [bare name](../spec/rmod.md#names). A mod may have several components, up to 64.
- **The schema** follows the [rules for that of a config](../spec/rmod.md#config-schemas), and is one of the files
  of the mod. So it is an object at the top. One without values, a marker, has no properties and is written `{}`.
- **The limits of a schema are for all of a mod's components together**, so that a registry has no more to check, and
  to keep, for a mod with many. That of the config is apart. What exactly holds is in the
  [specification](../spec/rmod.md#schemas-of-components).
- **`x-rune-asset` works in it** as in configs: each enemy can have its own image.
- **`x-rmod-project-only` is refused in it.** Only the project writes scenes, so it would say nothing.
- **Only what is for others to place is named.** What a mod keeps for itself on an entity stays as it is today, a
  name in its code.
- **Taking a component away, or a value from it, is a breaking change**, as for configs.

The mod finds it by a query, as it finds its config. The name is made of the mod's own name and the key:

```rust
const ENEMY: &str = "rune:component/@alice/enemies/enemy";

move_enemies.add_query(&[QueryFor::Mut(TRANSFORM.to_owned()), QueryFor::Ref(ENEMY.to_owned())]);
```

- **It is given by Rune, not chosen**, so that two mods never mean different things by one name.
- **Mods can spawn it too**, their own and others. That is how [`enemies` tells
  `pathfinding`](mod-config.md#what-belongs-in-a-config) which grid an entity is on, now with a schema that says what
  can be written. Nothing checks what a mod spawns by it, as nothing does now.
- **An entity can be there before the mod or come later.** A mod gives each what it needs, such as a `Sprite`, with
  a query for entities that have the component `Without` a mark of its own, in `Update`. One in `ModStartup` alone
  would miss those that come later. This is for the book, and for what `scribe new` writes.

## Scenes

`scenes/<name>.toml` in the project, where `<name>` is a bare name. TOML for [the reasons configs
are](mod-config.md#toml-only). Each `[[entity]]` may have

| Key | |
|---|---|
| `name` | Text. No two in a scene may be the same. It becomes Bevy's `Name`, which mods can read |
| `scene` | The name of [another scene](#more-than-one-scene), which is in the entity |
| `mods.<alias>.<component>` | The values of a component of a mod in `[mods]` of `rune.toml` |
| `rune.<component>` | The values of [one that Rune has](#what-rune-has) |

What exactly holds is in the [specification](../spec/rpak.md#scenes).

- **`mods` and `rune` are apart**, so that an alias can be anything. `rune` is the name of the runtime, as in `[compat]`
  and in `x-rune-`. The format itself knows no runtime: others would have their own, and ignore this one.
  One that is neither Rune nor in `[compat]` is refused, since most likely it is mistyped.
- **By alias**, as config files are. A mod that only others depend on has none. To place what it has, the project names
  it in `[mods]`, as [for its config](mod-config.md#which-mods-a-project-configures).
- **A list, not a table by name.** Most entities need no name, and an editor would have to make some up.
- **A component is there or not.** `mods.enemies.enemy = {}` is an enemy with nothing changed, and without the line it is
  none.
- **Defaults are in the mod's code**, as for configs, not filled in from the schema.
- **Everything in `scenes/` is a scene**, and anything else there an error, as in `config/`. That is why they are not
  in `assets`, where nothing says which `.toml` is one.
- **`main` is there from the start**, by convention. A project without it starts as projects do now, with what mods
  spawn.

### What Rune has

An entity needs a place, and a project should not need a mod to show an image. The names of Bevy's own components
would do, but they are those of modules in Rust that change with its versions, and their values are made for code: a
rotation is four numbers. Scenes would break with each version of Rune.

So Rune has a few of its own, with schemas as those of mods, which the runtime makes Bevy's of:

| | Values | Becomes |
|---|---|---|
| `rune.transform` | `position` of two or three numbers, `rotation` in degrees, `scale` as one number, or as two or three | `Transform` |
| `rune.sprite` | `image`, an asset. With `--minimal`, it is an error | `Sprite` |
| `rune.camera` | None | `Camera2d` |

- **Mods see what they become**, as before. Only the project writes Rune's.
- **Few, and only for what cannot be a mod.** Text is the next candidate. 3D needs meshes, which runtimes do not
  load yet.
- **A project cannot write Bevy's components by their names.** That could be allowed later, but not taken back.

### Checking

At the same places as configs, by the same function: `rune run` before a runtime starts, and `rune pack`, which also
checks that the assets are in the package. The web worker does as the front does.

```text
error: scenes/main.toml: entity 3 ("boss"): `mods.enemies.enemy.speed`: "fast" is not of type "number", for `@alice/enemies`
```

An alias that is not in `[mods]`, a component that the mod does not have, and one of Rune's that is not known are errors
that say what there is instead.

### Writing one

As for configs, an editor completes and checks a scene by a schema in `.rune`. There is one for all scenes of
a project, made of those of its mods, with `mods.<alias>` for each. A scene names it in its first line:

```toml
#:schema ../.rune/scene.schema.json
```

- **Not in `.rune/schemas/`**, where those of configs are, by alias: a mod can be called `scene`.
- **Written by `rune run` and `rune pack`** for projects with a `scenes/`, before scenes are checked, so that an editor
  helps to correct one. It depends on the mods, so it cannot be at an address, as that of `rmod.toml` is.
- **It holds the schemas themselves**, not paths to them, which are elsewhere on every machine. References in them are
  changed so that they lead to the same. Both Taplo and Tombi check by it.
- **It says what `rune` checks**, but for what a schema cannot: that names are there once, and that scenes and assets
  are there.

A mod written in Rust can have its schemas made of its structs, [as for
configs](mod-config.md#written-from-code): an example of the crate, `component_schemas`, prints a JSON object with all of
them by name. It is one for all components, since each example takes time to build, and the names cannot clash with that
of another example.

An editor in which entities are dragged about is a matter of its own. It would write these files, for which
`toml_edit` keeps comments.

## Passing them to the runtime

The front makes one JSON file of all scenes, next to the [configs](mod-config.md#passing-them-to-the-mod), and names it
in the list of mods as `scenes`:

```json
{
  "main": [
    {
      "name": "boss",
      "rune": { "transform": { "position": [10, 0], "scale": 2 } },
      "components": { "rune:component/@alice/enemies/enemy": { "speed": 5 } }
    }
  ]
}
```

- **Aliases are gone from it**: the runtime knows them no more than it does now.
- **The runtime spawns `main` before it loads any mod**, after the configs, so mods find it in `ModStartup` too.
- **Nothing changes in the interface of mods, nor in wasvy**, which already has a function to insert a component by its
  name and JSON.
- **Runtimes from before refuse the list**, as they do not know the field. It is written only for projects that have
  scenes, so others still run there. This is as it was for configs.
- **All scenes, not only `main`**, so that [loading others](#more-than-one-scene) changes nothing here.

## More than one scene

A game goes from one level to the next, and places the same camp ten times. Both are one thing: an entity that stands
for a scene.

```toml
[[entity]]
scene = "camp"
rune.transform = { position = [40, 0] }
```

The runtime spawns what is in `scenes/camp.toml` as children of that entity. So they move with it, and go when it does.
Bevy's hierarchy does the rest, and mods get no new functions.

`scene` is [in the format](../spec/rpak.md#scenes-in-scenes), not one of [what Rune has](#what-rune-has): it names a
file that the format has, and any tool can check that it is there without knowing the runtime. What a place is stays up to
each runtime.

For mods it is the component `rune:scene`, with the scene as `name`. They spawn it, and find the one that the project
placed.

- **The entity has what its component says.** A mod goes to the next level by writing another name to it: what the last
  scene placed is despawned, and what the next has is spawned, before that frame is drawn. Removing the component takes
  all away. What else a mod made a child of the entity stays.
- **The same name again changes nothing**, as writing a component also counts as a change where nothing is new. To start a
  level over, a mod spawns a new entity.
- **It is a type of the runtime**, registered under that name. So mods read and write it as they do Bevy's components,
  and the runtime sees changes as it does of any other.
- **A scene that contains itself**, through others too, is an error that is found before the start, as is one that is not
  there. All scenes are checked, not only those in `main`, since a mod can show any.
- **Names that mods write are not checked before**: one that is not there is an error in the log, and the entity has nothing.
- **Changing what is in a camp for one of the ten** is not possible at first. It would take the names of the entities
  in it.
- **A mod names a scene in its code, or takes the name in its config.** A keyword such as `x-rune-scene`, as there is
  one for assets, would let that be checked. It is not there yet.

## Connecting

Not designed, but it needs to say which button opens which door. **`name` is for that**: `gate` in a scene is one
entity. What is known so far:

- A mod cannot get at another entity by what is written in a component: in wasvy's interface an entity is a handle,
  which cannot be in JSON. By `Name` it can find one with a query.
- With a scene that is there ten times, a name is in the project ten times too. It has to be looked for in the same
  scene first.
- wasvy has no events for mods. A component that one mod spawns and the other asks for may do in their place.

## What was tried

With a mod of its own, in the native runtime without a window, spawning the entities by hand as the runtime would:

| | |
|---|---|
| A mod finds entities that it did not spawn, by a component with a name as above | Yes |
| It gets the values of each, `{}` where nothing is written, and moves each at its own speed | Yes |
| A part of a `Transform` is enough, such as `translation` | Yes, the rest is as by default |
| It reads the `Name` | Yes, as a string |
| It gives those a mark that have none, once each, also one that comes while running | Yes |
| Despawning an entity takes its children along | Yes |
| Taplo and Tombi check `[[entity]]` with such keys by a schema | Yes |

`hello_web` has since shown the same in the browser. Not tried: many entities. For many, note that a mod gets each component as
JSON [in every run](web.md) of a system.

## Steps

Each is of use without the next.

1. **Components in mods** (done): `[components.<name>]` in `rmod.toml`, their schemas in archives and the content hash,
   checked by `scribe publish` and the registry, and shown on its pages.
2. **One scene** (done): `scenes/main.toml`, checked by `rune run` and `rune pack`, in rpaks, and spawned, with
   `rune.transform`, `rune.sprite` and `rune.camera`. `hello_web` places its texts in one, as a component of its mod.
3. **For people** (done): the schema for editors, schemas from Rust structs [as for configs](mod-config.md#written-from-code),
   and a chapter in the book.
4. **More scenes** (done): `scene` of an entity, and `rune:scene` for mods.

Then connecting, with a design of its own. As for configs, step 1 had to be there before a public registry opens: a
`scribe` from before refuses a mod with components.

## Not taken

- **`[[entity]]` with keys as `"enemies.enemy"`**: shorter, but an alias `name` or `rune` would clash.
- **The entities in the mod's config**, as a list in its schema: possible today, and right where a thing makes sense to
  that mod alone. But an entity could then have the components of one mod only, and each mod would have a position of
  its own making.
- **Scenes in mods**, to bring a ready-made camp: rmods hold no assets either, and both should come together.

## Open questions

- **A parent within a scene**, `parent = "boss"`. A scene of its own does for some of it.
- **Settings for what is not on an entity**, such as the color of the background. That is likely not for scenes.
- **How many entities** make TOML and JSON too slow, and what a map of tiles is. Likely an asset that a mod reads.
- **`rotation` in 3D**: three angles, once there is something to turn.
