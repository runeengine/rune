---
name: make-a-rune-mod
description: Make, change or debug a mod for the Rune game engine, or the project it is in. Use it when a project has a `rune.toml` or a mod an `rmod.toml`, or when asked for a game or mod for Rune.
---

# Making a Rune mod

Rune runs projects made of mods. A mod is a WebAssembly component, written in Rust. It is not a Bevy plugin: it has no
`bevy` crate, and reaches the world only through the interface in its `wit/deps`.

Rune is new and changes without staying compatible. Go by the files in front of you, `rune --help` and the links below, not
by what you remember.

## Steps

1. **Look at what there is**: `rune toolchain list --format toon` shows the runtimes, and which one the project would use.
   Without a project, make one with `rune new NAME`, and work in its directory.
2. **Start the mod**: `rune scribe new mods/my_mod`. Building needs `rustup target add wasm32-wasip2` once.
3. **Name it in `rune.toml`**, and the Rune versions, which have to agree with `[compat]` in `mods/my_mod/rmod.toml`:

   ```toml
   [compat]
   rune = "0.0.2"

   [mods]
   my_mod = { path = "mods/my_mod" }
   ```

   If the mod draws, plays sound or reads keys, name that in `requires` of its `rmod.toml`, as
   [the book says](https://github.com/runeengine/rune/blob/main/book/src/writing-a-mod.md#what-it-needs-to-run).

4. **Write it** in `src/lib.rs`. Each system is in three places: a function of `Guest`, `System::new("name")` in `setup` with
   what it asks for in the same order as its parameters, and an `export` in `wit/world.wit`. What a system uses there, such as
   `query`, also goes in the `use` of that file, and is then there in Rust, as `Query`.
5. **Check it**: `rune check --format toon`. It builds the mods and lists all `problems` of the project, each with a `code`, a
   `message`, and maybe a `hint` and a `file`. What the compiler says is on stderr. Correct them and check again until the
   list is empty.
6. **Run it**: `timeout 20 rune run` opens a window, and never ends by itself, so `timeout` has to end it. On Linux without a
   display, put `xvfb-run -a` before `rune`. What the mod prints is in the output, and so is a panic, which `rune check` cannot
   find. Have each new system print once what it found, to see that it runs, and remove that when it does. What it looks like,
   you have not seen: ask the user.

## What goes wrong

- **Components go by their full type path and are JSON**, such as `bevy_transform::components::transform::Transform`. Nothing
  tells of a wrong path: the query just finds nothing.
- **`rune run --minimal` has no window, no log, and not all components.** A system that asks for a `Transform` does not run
  there, and nothing says so. Use it only for mods that neither draw nor place anything.
- **`setup` only registers systems.** It cannot read the config or the world.
- **Defaults in a schema are only for people.** Values that the project leaves out are missing, so the mod needs the same
  defaults in its code.
- **`.rune/`, `rune.lock` and the `.wasm` of a mod in Rust are written by `rune`.** Do not edit them.
- **`--no-build` uses the component that is there**, which may be older than the code.

## More

- [Writing a mod](https://github.com/runeengine/rune/blob/main/book/src/writing-a-mod.md): configs, components to place, signals and actions, assets, and
  using other mods. Read it before doing any of these.
- [Running a project](https://github.com/runeengine/rune/blob/main/book/src/running-a-project.md): `rune.toml` and `config/`.
- [Placing entities](https://github.com/runeengine/rune/blob/main/book/src/placing.md): `scenes/main.toml`.
- [The format of mods](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md): everything `rmod.toml` can have.
- [Examples](https://github.com/runeengine/rune/tree/main/examples): `projects/hello_web` has a mod with a config, a component and an
  image.
