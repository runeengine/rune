# What a mod requires of the runtime

Status: draft design. Nothing of it is implemented, so [the specification](../spec/rmod.md) says nothing of it yet.
What is said here of Bevy 0.20.1 and wasvy 0.0.11 is from reading their code, and the
[table of features](#features-of-bevy) was checked with Cargo.

A mod that shows a sprite is of no use in a runtime that draws nothing, as with `rune run --minimal`. Today it runs
there all the same, and mostly nobody is told. With this, a mod says what it needs, and `rune run` says what is
missing before anything starts.

## In short

```toml
# rmod.toml
[runtime.rune]
requires = ["render2d"]
```

1. A mod lists what it requires, by [names that Rune gives](#the-names).
2. `scribe publish` and the registry refuse names that are not known. `scribe publish` also warns of what looks
   [left out](#what-looks-left-out).
3. `rune run` collects what all mods require, those that other mods depend on included. If the way it is run lacks
   any of it, it says which mod requires what, and ends [before the start](#before-the-start).
4. What nobody declared is left to [the errors there are at run time](#at-run-time).

## Where it is written

In `[runtime.rune]`, which [only Rune reads](../spec/rmod.md#runtimes). `requires` is an optional list of strings.
Without it, a mod says nothing of what it needs, and runs as it does now.

- **Not in the format of rmods.** What there is to require is up to the runtime, and so far only Rune has use for
  this. Once another runtime needs it too, the frame moves to the format: that there is a list, and where. The names
  in it stay those of each runtime.
- **Each mod writes its own only**, not what the mods it depends on require. `rune run` puts them together, so a
  dependency can change what it needs without the mods above it.
- **Not a version.** Which releases of Rune will do is still said by `[compat]`. This is about one release, which
  can be run in several ways.

## The names

| Name | Includes | Promises | |
|---|---|---|---|
| `render` | | What drawing in 2D and 3D share. Not that there is a window | |
| `render2d` | `render` | Sprites, `Text2d`, the 2D camera | |
| `render3d` | `render` | Meshes, lights, the 3D camera | Added once Rune supports it |
| `window` | | A window | |
| `input` | | Input from the player | |
| `audio` | | Sound | No runtime [has it yet](#what-there-is-in-each-way-to-run) |
| `ui` | To be decided | Bevy's UI | Added once Rune supports it |

- **They are Rune's, not the names of Bevy's features.** Those say how Bevy is split into crates. They change with
  its versions, and [do not match](#where-they-do-not-match) what a mod can count on.
- **`window`, `input` and `audio` stand alone**: none includes another, nor `render`. A mod that draws and reads keys
  writes both.
- **What includes what is decided by Rune**, in one place. A mod does not have to write `render` next to `render2d`,
  but may: `["render", "render2d"]` means the same as `["render2d"]`.
- **A name that is not known is an error**, and so are `render3d` and `ui` until they are added. A misspelled name
  would otherwise require nothing, in a version that is never replaced.

## Required only

Everything in the list is a must. "Used if it is there" is left for later: a mod would then also need a way to ask
what there is, and nothing gives it one. It would get a key of its own, so `requires` can stay as it is.

## Checking

### When publishing

`scribe publish` checks the names before it sends anything, and the registry checks them again, as both do with
[schemas](mod-config.md#checking). The registry knows the names of Rune as it knows its keywords in schemas, from
`rune_manifest`. So a registry has to be updated before it takes mods with a new name.

```text
error: rmod.toml: [runtime.rune] requires `render2D`, which Rune does not know; it knows `render`, `render2d`, `window`, `input`, `audio`
```

### What looks left out

Mods name Bevy's components [by their paths](mod-config.md#passing-them-to-the-mod), as strings, so the paths are in
the wasm. `scribe publish` looks for them in the entry and warns if what they belong to is not declared:

```text
warning: sprites.wasm names `bevy_sprite::sprite::Sprite`, but rmod.toml does not require `render2d`
```

| In the wasm | Looks like |
|---|---|
| `bevy_sprite::`, `bevy_sprite_render::`, `bevy_camera::components::Camera2d`, `bevy_mesh::components::Mesh2d` | `render2d` |
| `bevy_camera::` otherwise, `bevy_render::`, `bevy_core_pipeline::` | `render` |
| `bevy_window::` | `window` |
| `bevy_input::` | `input` |
| `bevy_audio::` | `audio` |
| `bevy_pbr::`, `bevy_light::`, `bevy_camera::components::Camera3d`, `bevy_mesh::components::Mesh3d` | `render3d`, once it is there |
| `bevy_ui::` | `ui`, once it is there |

- **A warning, never an error**, and only in `scribe publish`: it can be wrong. A name can be there for a filter
  (`Without`), from a library, or for something that the mod can do without.
- **It can miss some too**, such as a path that is put together while running.
- **It has to look for these beginnings, not for whole names.** Compilers put strings next to each other with nothing
  between. In the `spinner` of `hello_web`, built for release, there is `struct Textbevy_sprite::text2d::Text2da
  transform is`.
- **The table is for one version of Bevy**, and has to be looked through with each new one.

### Before the start

`rune run` knows all mods once it has resolved them, whether from `path`, the store or an rpak. It adds what the
names include, and compares that with [what there is](#what-there-is-in-each-way-to-run). If anything is missing, it
names every mod that requires it, not only the first, and ends with an error. No runtime is started.

```text
error: this project cannot be run with --minimal, which does not have all that its mods require:
  `@alice/hud` 1.2.0 requires `render2d`
  `@bob/particles` 0.3.1, which `@alice/hud` depends on, requires `render2d`
run it without --minimal
```

It also refuses a name it does not know: a mod by `path` was never published, and one from a registry may be made for
a newer Rune.

The last line is only there if another way to run has all of it.

### At run time

What was not declared, and not noticed either, is left to the errors that there are. They are few:

| With `--minimal`, a mod that did not declare it | Today |
|---|---|
| Gives a component an image | The project [ends with an error](placing.md#what-rune-has) that names the image |
| Spawns a `Text2d`, a camera, or a `Sprite` without an image | It runs, and nothing is shown or said |

In the second case Bevy's types are known, as the runtime is built with them, but nothing draws them. A component
that the runtime was not built with, such as one of `bevy_ui`, is silent as well, in a window too: wasvy takes a name
it does not know for a component of the mod's own. So declaring is what makes this reliable, not the errors after it.

## What there is in each way to run

| | `render` | `render2d` | `window` | `input` | `audio` |
|---|---|---|---|---|---|
| `rune run` | Yes | Yes | Yes | Yes | No |
| `rune run --web` | Yes | Yes | Yes, the canvas | Yes, but [not tried](web.md#what-it-showed) | No |
| `rune run --minimal` | No | No | No | No | No |

- **The way it is run decides, not the build.** `rune-rt` is one executable, built with Bevy's renderer, also when
  `--minimal` leaves its plugins out.
- **`audio` is known but nowhere to be had**: Rune is built without `bevy_audio`. A mod that requires it can be
  published, and `rune run` refuses it until a runtime has sound.

This table is of one release, and the front [starts many](toolchains.md#front-and-runtimes). So it should not be the
front that has it. **Proposed**: the runtime says what it has in each way to run, in its `toolchain.toml`, which the
front reads already, and linked runtimes print. The check then comes after the toolchain is picked, and may have
downloaded one.

## Features of Bevy

What Rune has to turn on in Bevy 0.20.1 for each name, beside what it always does. "Brings" is what else Cargo then
turns on in `bevy`, as far as it matters here.

| Name | Features | Brings | In Rune today |
|---|---|---|---|
| `render` | `bevy_render`, `bevy_core_pipeline` | `bevy_camera`, `bevy_mesh`, `bevy_image`, `bevy_shader`, `bevy_window` | Yes |
| `render2d` | Those of `render`, `bevy_sprite_render`, `bevy_text`, `default_font` | `bevy_sprite`, `bevy_material` | Yes |
| `render3d` | Those of `render`, `bevy_pbr` | `bevy_light`, `bevy_material` | No |
| `window` | `bevy_winit`; `x11` and `wayland` on Linux | `bevy_window` | Yes |
| `input` | `mouse`, `keyboard`, `touch`, `gestures`; `bevy_gilrs` for gamepads | `gamepad`, by `bevy_gilrs` | Without gamepads |
| `audio` | `bevy_audio`, and one for each format, such as `vorbis` | | No |
| `ui` | `bevy_ui`, `bevy_ui_render` | `bevy_sprite_render`, `bevy_text`, and all of `render` | No |

"In Rune today" is the feature `render` of [`bevy_rune`](../../crates/bevy_rune), which is `render`, `render2d` and
`window` at once. `rune-rt` and the web runtime are always built with it. Formats of images (`image_formats`) have no
name here: they come with `render`.

### Where they do not match

- **`bevy_render` always brings `bevy_window`**, by way of `bevy_camera`. That is only the types of windows: what
  opens one is `bevy_winit`. So that `render` promises no window is a rule of Rune, which the features do not show.
- **`bevy_window` turns on mouse, keyboard, touch and gestures** in `bevy_input`, so Cargo has them on with `render`
  already. But it is `bevy_winit` that fills them in, and `bevy_gilrs` for gamepads. `bevy_input` itself has no
  feature: it is always there, while its plugin is only in `DefaultPlugins`, not with `--minimal`.
- **Both cameras are in `bevy_camera`**, and `Mesh2d` and `Mesh3d` both in `bevy_mesh`. No feature tells 2D from 3D
  there.
- **`Text2d` is in `bevy_sprite`, but only with `bevy_text`**, which neither `bevy_sprite` nor `bevy_sprite_render`
  turns on.
- **`2d`, `3d`, `ui` and `audio` of Bevy are something else**: collections for whole apps. Its `2d` turns on
  `bevy_winit` and gamepads, among others.
- **`bevy_audio` alone plays no file**: each format is a feature of its own.

## Steps

1. **The names**, and what includes what, in `rune_manifest`, which reads `requires`. `rmod_manifest` keeps only the
   names of the tables in `[runtime]` today, so it has to hand on what is in them, without knowing it.
2. **Publishing**: `scribe publish` and the registry refuse what is not known. The
   [specification](../spec/rmod.md#runtimes) says what may be written.
3. **Running**: what each runtime has, and the check in `rune run`.
4. **The warning** in `scribe publish`.

Steps 1 and 2 should be there before a public registry opens: until then, whatever is in the table is published
unchecked.

## Open questions

- **Keys that are not known in `[runtime.rune]`**: with `require = [...]`, a mod would require nothing without
  knowing. Refusing them when publishing, as [`rune pack` does for `html`](web-exports.md#the-manifest), would
  prevent that.
- **What `input` promises**: gamepads are not there today. Either it says that they may be missing, or they get a name.
- **Whether more should be an error at run time**, such as `Text2d` with `--minimal`, as images are.
- **Pages that run an rpak** on a site do not go through `rune`. The web worker would have to check too.
- **What the project itself needs**: a scene with `rune.sprite` or `rune.camera` needs `render2d`, but a project is no
  mod and declares nothing. `rune` could tell from the scenes.
- **Whether `rune pack` checks anything**: it does not know how the rpak will be run, but could refuse unknown names.
- **Whether `ui` includes `render2d`**: in Bevy its renderer needs that of sprites.
