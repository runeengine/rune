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
  | `rune.scene` | The `name` of [another scene](#scenes-in-scenes), which is placed here |

- `name` is for mods to find the entity by. No two can have the same.

`rune run` and `rune pack` check scenes before anything starts, and say what is wrong.

Text editors with support for TOML, such as Taplo (Even Better TOML) and Tombi, complete and check them too, by the first
line. It names a file that `rune run` writes for your project, with the components of all its mods. So run the project
once after you made the scene, added a mod or cloned the project.

## Scenes in scenes

`main` is the scene that is there from the start. Others are files next to it, such as `scenes/camp.toml`, and are there
where an entity has them:

```toml
[[entity]]
rune.scene = { name = "camp" }
rune.transform = { position = [-200, 0] }

[[entity]]
rune.scene = { name = "camp" }
rune.transform = { position = [200, 0], scale = 0.5 }
```

All that is in the camp is moved, turned and scaled with the entity, and goes when that does. A scene can have others
in it, but not itself. What is in one camp cannot be changed for a single one yet.

A game with levels has one scene for each, and one entity that has the current one. A mod goes to the next by changing
that, [as it says](writing-a-mod.md#scenes).

To have your own components to place, [write a mod](writing-a-mod.md#components-to-place).
