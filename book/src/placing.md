# Placing things in a scene

What is there when a project starts can be written down, without code: a camera, an image, three enemies, one of them
faster. Each is an entity, and they are listed in `scenes/main.toml`:

```toml
#:schema ../.rune/scene.schema.json

[[entity]]
rune.camera = {}

[[entity]]
rune.transform = { position = [-100, 0] }
mods.enemies.enemy = { speed = 2 }

[[entity]]
name = "boss"
rune.transform = { position = [100, 0], scale = 2 }
mods.enemies.enemy = { speed = 5 }
```

An entity is what its components make of it. Here each enemy is one because it has the component `enemy` of the mod that
`rune.toml` calls `enemies`. What a component is not told is as the mod has it by default: `mods.enemies.enemy = {}` is
an enemy with nothing changed.

- `mods.<mod>.<component>` is a component of a mod in `[mods]` of `rune.toml`. To place what a mod has that only other
  mods need, name it there too.
- `rune.<component>` is one that Rune has:

  | | |
  |---|---|
  | `rune.camera` | What is seen, in 2D. Without a camera, nothing is |
  | `rune.transform` | `position`, to the right and up, `rotation` in degrees and `scale` |
  | `rune.sprite` | An `image`, by its path inside `assets` |

- `scene` is the name of [another scene](#scenes-in-scenes), which is placed here.
- `on` says [what happens](#when-something-happens) when one of its components gives a signal.
- `name` is for that, and for mods to find the entity by. No two can have the same.

`rune run` and `rune pack` check scenes before anything starts, and say what is wrong.

Text editors with support for TOML, such as Taplo (Even Better TOML) and Tombi, complete and check them too, by the first
line. It names a file that `rune run` writes for your project, with the components of all its mods. So run the project
once after you made the scene, added a mod or cloned the project.

## When something happens

A button of one mod can open a door of another, without code. Mods say which **signals** their components give, such as
`pressed`, and which **actions** they can be told to do, such as `open`. You join them:

```toml
[[entity]]
mods.ui.button = { label = "Open" }
on.mods.ui.button.pressed = [{ to = "gate", do = "mods.castle.door.open" }]

[[entity]]
name = "gate"
mods.castle.door = {}
```

- `on` is written at the entity that gives the signal, with the path of its component and the name of the signal.
- `do` is what should be done, `mods.<mod>.<component>.<action>`.
- `to` is the `name` of the entity that does it, in the same scene. Without it, it is the entity itself.
- Some actions are for a whole mod, such as to add to a score, and not for one entity. They are written without a
  component, and without `to`: `{ do = "mods.score.add" }`. These work from any scene.
- The list can have several, such as for two doors. All of them are told in the next frame, in no certain order.
- In a [scene that is placed several times](#scenes-in-scenes), each button opens the door that was placed with it.

Your editor completes the signals and actions that your mods have. The page of a mod in a registry lists them too.

## Scenes in scenes

`main` is the scene that is there from the start. Others are files next to it, such as `scenes/camp.toml`, and are there
where an entity has them:

```toml
[[entity]]
scene = "camp"
rune.transform = { position = [-200, 0] }

[[entity]]
scene = "camp"
rune.transform = { position = [200, 0], scale = 0.5 }
```

All that is in the camp is moved, turned and scaled with the entity, and goes when that does. A scene can have others
in it, but not itself. What is in one camp cannot be changed for a single one yet.

A game with levels has one scene for each, and one entity that has the current one. A mod goes to the next by changing
that, [as it says](writing-a-mod.md#scenes).

To have your own components to place, [write a mod](writing-a-mod.md#components-to-place).
