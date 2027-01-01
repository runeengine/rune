# What a mod requires of the runtime

Status: draft design. All of [the steps](#steps) are implemented. What can be written is in
[the specification](../spec/rmod.md#runtimes).

What is said here of Bevy 0.20.1 and wasvy 0.0.11 is from reading their code, and the
[table of features](#features-of-bevy) was checked with Cargo.

A mod that shows a sprite is of no use in a runtime that draws nothing, as with `rune run --minimal`. Without more, it
runs there all the same, and mostly nobody is told. With this, a mod says what it needs, and `rune run` says what is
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

They, what each promises and what it includes are in [the specification](../spec/rmod.md#runtimes): `render`,
`render2d`, `render3d`, `window`, `input`, `audio` and `ui`.

- **They are Rune's, not the names of Bevy's features.** Those say how Bevy is split into crates. They change with
  its versions, and [do not match](#where-they-do-not-match) what a mod can count on.
- **`window`, `input` and `audio` stand alone**: none includes another, nor `render`. A mod that draws and reads keys
  writes both.
- **What includes what is decided by Rune**, in one place. A mod does not have to write `render` next to `render2d`,
  but may: `["render", "render2d"]` means the same as `["render2d"]`.
- **`ui` includes `render2d`**, as Bevy draws its UI with what draws sprites, and always turns that on.
- **A name that is not known is an error.** A misspelled name would otherwise require nothing, in a version that is
  never replaced.

## Required only

Everything in the list is a must. "Used if it is there" is left for later: a mod would then also need a way to ask
what there is, and nothing gives it one. It would get a key of its own, so `requires` can stay as it is.

## Checking

### When publishing

`scribe publish` checks the names before it sends anything, and the registry checks them again, as both do with
[schemas](mod-config.md#checking). The registry knows the names of Rune as it knows its keywords in schemas, from
`rune_manifest`. So a registry has to be updated before it takes mods with a new name.

```text
error: rmod.toml: `requires` in [runtime.rune] has "render2D", which is not known; there is `render`, `render2d`, `render3d`, `window`, `input`, `audio`, `ui`
```

Both refuse keys in `[runtime.rune]` other than `requires` too, as [`rune pack` does for `html`](web-exports.md#the-manifest).
With `require = [...]`, a mod would otherwise require nothing, without its author knowing. `rune run` ignores them, so a
mod by `path` that is misspelled like that runs.

### What looks left out

Mods name Bevy's components [by their paths](mod-config.md#passing-them-to-the-mod), as strings, so the paths are in
the wasm. `scribe publish` looks for them in the entry and warns if what they belong to is not declared:

```text
warning: sprites.wasm names `bevy_sprite::...`, but `requires` in [runtime.rune] of rmod.toml does not have `render2d`
```

| In the wasm | Looks like |
|---|---|
| `bevy_render::`, `bevy_core_pipeline::`, `bevy_camera::`, `bevy_mesh::`, `bevy_post_process::`, `bevy_anti_alias::` | `render` |
| `bevy_sprite::`, `bevy_sprite_render::`, `bevy_text::`, `bevy_camera::components::Camera2d`, `bevy_mesh::components::Mesh2d` | `render2d` |
| `bevy_pbr::`, `bevy_light::`, `bevy_gltf::`, `bevy_camera::components::Camera3d`, `bevy_mesh::components::Mesh3d` | `render3d` |
| `bevy_window::` | `window` |
| `bevy_input::` | `input` |
| `bevy_audio::` | `audio` |
| `bevy_ui::`, `bevy_ui_render::`, `bevy_ui_widgets::` | `ui` |

- **Each name once**, and not one that comes with another that is missing: whoever adds `render2d` needs no `render`.
- **Only for mods that work with Rune**, by their `[compat]`.
- **A warning, never an error**, and only in `scribe publish`: it can be wrong. A name can be there for a filter
  (`Without`), from a library, or for something that the mod can do without.
- **It can miss some too**, such as a path that is put together while running.
- **It has to look for these beginnings, not for whole names.** Compilers put strings next to each other with nothing
  between. In the `spinner` of `hello_web`, built for release, there is `struct Textbevy_sprite::text2d::Text2da
  transform is`.
- **The table is for one version of Bevy**, and has to be looked through with each new one.

### Looking into an rpak

`rune rpak inspect` adds up what all mods in an rpak require, those that only other mods need included, and shows it
with what each requires itself:

```text
needs:   render, render2d, audio (1 mod does not say what it needs)
mods:    3
  hud 1.2.0  210.4 kB  not locked  rune: ^0.3  needs: render, render2d
  @bob/music (needed by another mod) 0.3.1  88.1 kB  not locked  rune: ^0.3  needs: audio
  old 0.1.0  64.0 kB  not locked  rune: ^0.3  needs: not declared
```

- **The project's scenes count too**: one with `rune.sprite` or `rune.camera` needs `render2d`.
- **These are the Cargo features** that a runtime for this one rpak would have to be built with.
- **Mods that do not say are counted**, as the sum may lack what they need.

### Before the start

`rune run` knows all mods once it has resolved them, whether from `path`, the store or an rpak. It adds what the
names include, and compares that with [what there is](#what-there-is-in-each-way-to-run). If anything is missing, it
names every mod that requires it, not only the first, and ends with an error. No runtime is started.

```text
error: the project cannot be run with --minimal, which does not have all that its mods require:
  `@alice/hud` 1.2.0 requires `render`, `render2d`
  `@bob/particles` 0.3.1 (needed by another mod) requires `render`, `render2d`
run it without --minimal
```

It also refuses a name it does not know: a mod by `path` was never published, and one from a registry may be made for
a newer Rune.

The last line is only there with `--minimal`. That is refused before a toolchain is picked, so nothing is downloaded
for it.

### At run time

What was not declared, and not noticed either, is left to the errors that there are. They are few:

| With `--minimal`, a mod that did not declare it | Today |
|---|---|
| Gives a component an image | The project [ends with an error](placing.md#what-rune-has) that names the image |
| Spawns a `Text2d`, a camera, or a `Sprite` without an image | It runs, and nothing is shown or said |

In the second case Bevy's types are known, as the runtime is built with them, but nothing draws them. A component
that the runtime was not built with is silent as well, in a window too: wasvy takes a name it does not know for a
component of the mod's own. So declaring is what makes this reliable, not the errors after it.

## What there is in each way to run

| | All of the names |
|---|---|
| `rune run` | Yes |
| `rune run --web` | Built with all. Of input and sound, [nothing was tried](web.md#what-it-showed) |
| `rune run --minimal` | None |

- **The way it is run decides, not the build.** `rune-rt` is one executable, built with Bevy's renderer, also when
  `--minimal` leaves its plugins out.
- **A runtime can be built with less**, by leaving out [Cargo features](#features-of-bevy). None that is released is.

This table is of one release, and the front [starts many](toolchains.md#front-and-runtimes). So it should not be the
front that has it. The runtime says what it has, as `features` in its `toolchain.toml`, which the front reads already,
and linked runtimes print. So that check comes after the toolchain is picked, and may have downloaded one.

- **`--minimal` has nothing of it, whichever runtime it is.** That is part of the contract, so the front knows it.
- **`--web` has the same as a window**, as the web runtime comes with the toolchain, from the same build.
- **A runtime that does not say has nothing**, such as those from before `features`, which nobody uses.

## Features of Bevy

[`bevy_rune`](../../crates/bevy_rune) and [`rune`](../../crates/rune) have a Cargo feature for each name, and `web`. All
are on by default. These are the features of Bevy 0.20.1 that each turns on:

| Feature | Features of Bevy |
|---|---|
| `render` | `bevy_render`, `bevy_core_pipeline`, `bevy_camera`, `bevy_image`, `bevy_shader`, `bevy_color`, `bevy_mesh`, `bevy_post_process`, `bevy_anti_alias`; the formats `png`, `jpeg`, `webp`, `bmp`, `gif`, `ktx2` with `zstd_rust`, and `hdr` |
| `render2d` | Those of `render`, `bevy_sprite`, `bevy_sprite_render`, `bevy_text`, `default_font` |
| `render3d` | Those of `render`, `bevy_pbr`, `bevy_light`, `bevy_gltf`, `tonemapping_luts` |
| `window` | `bevy_window`, `bevy_winit`, `x11`, `wayland` |
| `input` | `bevy_gilrs`, `keyboard`, `mouse`, `touch`, `gestures` |
| `audio` | `bevy_audio`, `vorbis`, `mp3`, `wav`, `flac` |
| `ui` | Those of `render2d`, `bevy_ui`, `bevy_ui_render`, `bevy_ui_widgets`, `bevy_input_focus`, `ui_picking` |
| `web` | `web`, `webgl2` |

Mods find `AudioPlayer` as `bevy_audio::audio::AudioPlayer<bevy_audio::audio_source::AudioSource>`. As it is generic,
`reflect_auto_register` leaves it out, and so does Bevy's plugin for sound. The runtime registers it.

What no mod has to declare:

- **Always there**: `bevy_asset`, `bevy_log`, `serialize`, `reflect_auto_register`, `bevy_state`, `multi_threaded`.
- **Of where it runs**: `web`. It is a feature of the crates, but not a name for mods.
- **For developing**: `debug`, `track_location` and `bevy_dev_tools`, in the feature `dev`, which is off by default.

Without `window`, but with the rest, nothing opens a window and a loop runs the schedule, 60 times a second.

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
- **`tonemapping_luts` does not build without `zstd_rust`** or `zstd_c`, which it leaves to choose.
- **`bevy_ui_widgets` panics without `bevy_picking`**, once the app runs. It builds without, and does not turn it on.
  `ui_picking` does.

## Steps

1. **The names** (done), and what includes what, in `rune_manifest`, which reads `requires`. Cargo features of the
   runtime by the same names, and what an rpak needs in all in `rune rpak inspect`.
2. **Publishing** (done): `scribe publish` and the registry refuse what is not known.
3. **Running** (done): what each runtime has, and the check in `rune run`.
4. **The warning** (done) in `scribe publish`.

## Open questions

- **Whether more should be an error at run time**, such as `Text2d` with `--minimal`, as images are.
- **Pages that run an rpak** on a site do not go through `rune`. The web worker would have to check too.
- **Whether `rune pack` checks anything**: it does not know how the rpak will be run, but could refuse unknown names.
