# The interface of mods

Status: draft. All four [steps](#steps) are implemented: `rmod:api`, in
[`mod_host`](../../crates/mod_host/wit/rmod-api.wit), and the library [`rune_mod`](../../crates/rune_mod). It took the
place of wasvy's interface, `wasvy:ecs@0.0.11`. Most of it is not bound to Rune or Bevy.

Rune was built on [wasvy](https://github.com/wasvy-org/wasvy) when this was written, and now has nothing of it: what
it still did is in `mod_host` too. What is said here of it, and of Bevy 0.20.1, is from reading their code. [What was tried](#what-was-tried) has been
run.

## In short

1. The WIT package **`rmod:api`** replaces `wasvy:ecs`. It is a base that any runtime can have. What only Rune has
   will go in a package of its own, once there is something. Entities, queries and commands stay much as they are.
2. **Common names** for what most mods need, such as `rmod:transform`, so that they do not have to name types of Bevy.
3. **One function runs all systems** of a mod. With [a library](#the-library-for-rust), a system in Rust is a plain
   function, and a mod has no WIT of its own.
4. **Config**: a function, `config.get()`. It works in `setup` too, and no mod can change a config.
5. **Resources**: a param of a system, as a query is. Mods can make their own, which is also where a mod keeps what it
   has to remember.
6. **Events**: params to write and to read them. Each reader gets each event once.
7. **Assets**: by path, never by handle. A mod can wait for one to load, and read what is in a file.

| | With wasvy's interface | Here |
|---|---|---|
| Systems | Each is a function that the mod exports, named in its own WIT | One function, `run` |
| Config | A component, by a query. Not in `setup`, and any mod can change it | `config.get()` |
| Transform, time | By the paths of Bevy's types | By names of the base |
| Resources of Bevy | By a query, which is an accident of Bevy 0.20 | A param |
| Resources of mods | An entity that the mod spawns, of which there may be several | A param, and there is one |
| Events | None. Entities spawned and despawned in their place | Params |
| Assets | A path in a component. Whether it has loaded cannot be seen | The same, and `assets` |

## What does not change

- **Values are JSON**, as bytes. In a browser, a string would be decoded to JavaScript's and encoded again between the
  mod and the runtime, and bytes are only copied.
- **A new instance of the mod for each run of a system**, so nothing in its memory lasts. [Why](web.md#what-it-showed).
- **A system says in `setup` what it uses**, and is called with that. Bevy runs systems at the same time that do not get
  in each other's way, and has to know this before.

## The package

The rmod format [knows no runtime](rmod-format.md): `[compat]` says which ones a mod is for. What a mod is built against
should not be Rune's alone either, where it does not have to be.

```wit
package rmod:api@0.1.0;

world guest {
	import config;
	import assets;
	use app.{app, param};

	/// Runs once when the mod is loaded, to declare its systems.
	export setup: func(app: app);

	/// Runs the system that was declared with this `id`. `params` are what it asked for, in that order.
	export run: func(id: u32, params: list<param>);
}
```

- **No types of Bevy and no names of Rune** are in it.
- **An interface for each thing**: `app`, `ecs`, `events`, `config` and `assets`. A mod that does not use `config` or
  `assets` does not import them once it is built. The others are always there, as `run` names their types.
- **It assumes entities, components and systems.** A runtime without those could only imitate it.
- **Its version is its own**, not that of Rune: many releases will not change it. A runtime has one version of it, and
  refuses other mods when it loads them, with an error that names both versions. This is as the
  [rules before 1.0.0](toolchains.md#until-the-runtime-is-100) have it. What holds later is not decided.
- **`wasvy:ecs` is removed in the same change**, not kept next to it.
- **Left out** are wasvy's `serialize`, since the format is always JSON, `invoke`, since no component has methods for
  mods, and schedules with names, since Rune has none.

### What only Rune has

It goes in a second package, **`rune:api`**, also when it would be handy in the base. For now there is nothing to put
there, so it is not made. Kinds of assets that depend on an engine, such as shaders, are a likely first.

Only the interfaces that a mod uses are among its imports once it is built. So one that uses `rune:api` can be told
from one that does not, by its file, and a registry can show [that](registries.md).

### Not a standard yet

Rune is the only runtime that will have the base, and one that is only tried once fits only that one. So for now it is
kept apart, and no more:

- **The WIT is in this repository**, as a package of its own that can be moved out.
- **It changes freely**, as everything does until 1.0.0. The [rmod specification](../spec/rmod.md) does not speak of it.
- **It becomes a specification when a second runtime appears.** That has to say what WIT cannot, with tests that all
  runtimes share: the order of systems, when an event arrives, when commands take effect, and which way the axes go.

### Systems

```wit
resource system {
	/// `id` is what `run` is called with, and `name` is for logs.
	constructor(id: u32, name: string);
	after: func(other: borrow<system>);
	before: func(other: borrow<system>);

	// What it is called with, in this order.
	add-commands: func();
	add-query: func(query: list<query-for>);
	add-resource: func(access: resource-for);
	add-event-reader: func(event: string);
	add-event-writer: func(event: string);
}

variant param {
	commands(commands),
	query(query),
	%resource(res),
	event-reader(event-reader),
	event-writer(event-writer),
}
```

With wasvy's interface, a mod writes each system three times: as a function, in its WIT, and by its name in `setup`.
That the three fit is only found when the system runs. Here the exports are the same for all mods, so a library can
have them, and there is one WIT for everybody.

- **The mod chooses the `id`**, and the runtime only gives it back. It can be the place in a list, or what a library
  makes of it. A number, so that finding the system takes no comparing of names in each run.
- **The `name` is for people.** It need not be unique, and nothing is found by it.
- **A `run` with an `id` that the mod does not know** is a mistake of the runtime, and the mod should trap.

### Names

A mod names components, resources and events as text, and the functions being neutral helps little if that text is
`bevy_transform::components::transform::Transform`. Such a mod is bound to Bevy, and to a version of it. So what a name
starts with says whose it is:

| | Name | Who has it |
|---|---|---|
| [Common](#common-names) | `rmod:transform` | The base |
| Component of a mod | `rmod:component/@alice/enemies/enemy` | The mod that is named |
| Resource of a mod | `rmod:resource/@alice/score/score` | |
| Event of a mod | `rmod:event/@alice/enemies/hit` | |
| Type of Bevy | `rune:bevy/bevy_sprite::sprite::Sprite` | Rune only |
| Anything else | `marker` | Mods among themselves |

- **Components of mods were called `rune:component/` before.** They and their schemas are part of an rmod, which is not
  Rune's.
- **Types of Bevy stay within reach**, as the common names will not have everything. Their prefix is new. It makes a
  mod that needs Rune easy to recognise, and lets another runtime refuse it with an error that says why.
- **A name cannot be seen in the imports**, so a mod that imports only the base can still need Rune by a name. Its
  `[compat]` has to say so. Whether tools can find it is an [open question](#open-questions).
- **What Rune adds itself** starts with `rune:` too, so far `rune:scene`, a component that shows a
  [scene](placing.md#more-than-one-scene).
- **A name that starts with `rmod:` or `rune:` and is not known is refused**, so that more can be added. So is the
  path of a type of Bevy without `rune:bevy/`, which would else be a component that nothing has.

### Common names

The base says what some components and resources are called and what is in them, and each runtime makes its own types of
them. In Rune, `rmod:transform` is Bevy's `Transform`, and a mod that changes one changes the other. The first two are

| | | |
|---|---|---|
| `rmod:transform` | Component | `position` and `scale` of three numbers, `rotation` as a quaternion, `[x, y, z, w]` |
| `rmod:time` | Resource, only to read | `delta` and `elapsed`, in seconds |

- **Few, and added one at a time**, by what mods use most. Next are likely input, images and text.
- **Each has to make sense without Bevy.** What only Bevy has stays under `rune:bevy/`.
- **They keep mods from breaking with Bevy** too. When it renames a type, or moves a field, only Rune changes.
- **All fields are there** when a mod reads one, and have to be there when it writes one.
- **Naming both** `rmod:transform` and Bevy's own in one query is refused if either is to be changed: they are the same
  component.

Scenes [have a transform too](placing.md#what-rune-has), `rune.transform`, whose `rotation` is in degrees, since
people write it. The two should go by the same words, as they do with `position` and `scale`.

## Config

```wit
interface config {
	/// The config the project gives this mod, by its schema. `{}` if the mod takes none.
	/// Also works in `setup`.
	get: func() -> json;
}
```

Configs were a component [at first](mod-config.md#passing-them-to-the-mod), because wasvy does not tell a function
which mod calls it. `mod_host` is Rune's, and makes the state that functions work on for each run. So that can hold
the mod, without a linker for each.

- **`setup` can read it.** Which systems a mod has can depend on its config, and one that is turned off costs nothing.
- **No mod can change it, nor read that of another.** What another mod should know is in `bind`, or in a resource.
- **No param is needed**, since nothing writes configs while systems run.
- **An editor could still replace it** between two frames, and systems see it the next time they run. `setup` does not
  run again. There is nothing for that yet: configs are fixed when the app starts.
- **The component `rune:config/<mod>` is gone.** With it, a mod depended on how Rune passes configs.

The name of the mod is no longer in its code, so renaming one does not silently leave it without a config.

A large config is still parsed in each run that asks for it. What is needed of it often is better kept in a resource.

## Resources

```wit
variant resource-for {
	ref(name),
	mut(name),
}

/// The one value of its type in the world.
resource res {
	/// `none` if there is none now.
	get: func() -> option<json>;
	/// Traps if there is none, or if the system did not ask for it with `mut`.
	set: func(value: json);
}
```

`commands` gets `insert-resource(name, value)` and `remove-resource(name)`.

**Bevy 0.20 keeps a resource as a component of an entity of its own.** So mods can read and change those of Bevy
already, by a query, such as the time. This is new in 0.20 and is nowhere promised to mods. A param says what is
meant, does not ask other runtimes to do the same, and can stay when Bevy changes this again.

- **Which ones of Bevy**: those registered for reflection that JSON can hold. Asking for a type that Bevy has but that
  is no resource is an error when the system is made.
- **Those of mods are made by `insert-resource`**, which replaces the one that is there. As with all commands, it is not
  there yet for the system that made it.
- **`get` can give `none`**, since the mod that makes it may be loaded later, or not be there.
- **A mod cannot insert or remove those of Bevy**, only change them. Bevy's own systems fail without some of them.
- **A resource stays when its mod is unloaded.** After a new build of the mod while the game runs, it finds its state
  again, if it only makes the resource where `get` gives `none`.

**This is where a mod keeps state**: a score, or whose turn it is. Until now that took an entity that only it knew.

Mods can also query one of Bevy as before. That is not prevented, but not the way to do it. Those of mods are only
reached as resources: the same name in a query is another thing, or is refused if it starts with `rmod:resource/`.

## Events

```wit
interface events {
	record event {
		/// What it is about, such as the button that was pressed.
		entity: option<entity>,
		value: json,
	}

	resource event-reader {
		/// The events since this system last read them, oldest first.
		read: func() -> list<event>;
	}

	resource event-writer {
		write: func(entity: option<borrow<entity>>, value: json);
	}
}
```

They wait until a system reads them, as Bevy's `Messages` do:

- **Each system that reads gets each event once.** The runtime remembers how far it is, as the mod cannot.
- **An event is there at once**, for systems that run later in the same frame. Others get it in the next one. Two mods
  cannot order their systems against each other, so which it is between mods must not matter.
- **Events that nobody reads are dropped** after about two frames, or after two fixed steps if those are further
  apart. So systems in `FixedUpdate` miss none either.
- **A mod that is loaded later misses what was before.** It gets all that is written once its systems are there, which
  they are before its own `Startup`. What is still true then belongs in a resource or a component,
  not in an event.
- **If a system fails after reading, its events are gone.**
- **`entity` is apart from the value**, since an entity is a handle, which JSON cannot hold.
- **Anyone can write and read any event**, by its name. Nothing checks the value, as nothing checks a component that a
  mod spawns.

**Events of Bevy are not among them**, such as a single key press. `ButtonInput` is a resource and does for most of it.
What is missing is mostly the text that is typed.

### Connecting

[Connecting](connecting.md) a button to a door needs little more from the interface. A signal and an action are both
events, with names that follow from what mods declare in `rmod.toml`: `rmod:signal/<mod>/<component>/<name>` and
`rmod:action/<mod>/<component>/<name>`, or `rmod:action/<mod>/<name>` for a whole mod. Where a project joins them, the runtime reads the one and writes the other.
Neither mod knows of the other. `entity` says which button was pressed, and which door is to open.

With `query.get(entity)`, a mod reads and changes what the entity of an event has.

## Assets

They are in the base. A path in `assets/`, loading and reading a file depend on no engine, and a mod that only reads a
table of items should not be one for Rune.

```wit
interface assets {
	/// The kinds of `x-rmod-asset`.
	enum kind { image, file }

	variant state {
		loading,
		loaded,
		/// Why, for a log.
		failed(string),
	}

	/// Starts loading an asset of the project, unless this mod has it already, and says how far it is.
	/// It stays loaded until `unload`, or until the mod is gone.
	load: func(path: string, kind: kind) -> state;
	unload: func(path: string, kind: kind);

	/// What is in a `file`. `none` unless it is loaded.
	read: func(path: string) -> option<list<u8>>;
}
```

**By path, not by handle.** A handle of Bevy keeps an asset loaded for as long as someone has it, and a mod has
nothing for longer than one run. In components an asset is a path [already](mod-config.md#using-it). The runtime holds
what the mod loaded, by mod and path.

- **`load` can be called in every frame** until it says `loaded`. The first call starts it. So one function is enough to
  load ahead, and to wait.
- **`read` is what [configs](mod-config.md#what-is-left-out) left out**: a table of items, a dialog, a map of tiles. It
  copies the whole file, so a mod reads it once and keeps what it needs in a resource or in entities.
- **Only assets of the project**, by a path as [in a config](../spec/rmod.md#assets-in-schemas). Others are `failed`,
  also those in the directories of mods, which a component can name today.
- **No param is needed**: starting to load changes nothing that systems see, and reading gets in nobody's way.
- **One that failed stays so** until the mod calls `unload` and tries again.
- **A mod reads only what it loaded itself**, not what another mod did.
- **They do not work in `setup`**, which runs while the mod is still being loaded.
- **With `--minimal`, loading an `image` ends the app with an error**, as naming one in a component does.

### Kinds

| | What a mod can rely on | Beyond that |
|---|---|---|
| `file` | Any file, as bytes | |
| `image` | PNG and JPEG | Other formats, if the runtime reads them. Rune has BMP, GIF and WebP |

- **A minimum that every runtime has to read**, so that a mod with images is not bound to one. It is PNG and JPEG for
  now, and [still to be settled](#open-questions).
- **More kinds come to the base** when they make sense for any runtime, such as sounds and fonts. Fonts also need a way
  into a component, as Bevy's `Font` is not registered for reflection.
- **Those of an engine**, such as shaders, go in `rune:api`.

### The keyword in schemas

A schema marks a string as an asset with [`x-rmod-asset`](../spec/rmod.md#assets-in-schemas), a keyword of the rmod
format, with the same kinds as above. It was `x-rune-asset` before, which other runtimes had to ignore: they would
neither have checked the file nor known that it is one.

- **`x-rune-asset` is gone**, not kept next to it. `x-rune-` stays reserved for kinds that only Rune has.
- **Breaking for mods that had it**, whose schemas have to be changed. It was done before a public registry opens, as
  [all in schemas](mod-config.md#compatibility).

### In components

`{ "Path": "player.png" }` is how Bevy writes the handle of an asset, and is fine under `rune:bevy/`. A common name
cannot have that. The simplest would be the path alone, as a string, as it is in configs. It is to be settled with the
first [common name](#common-names) that has an asset, likely for showing an image.

## The library for Rust

Without one, a mod takes its params out of a list, and JSON out of bytes. `rune_mod`, a crate of its own in this
repository, makes systems of plain functions, much as Bevy does. This is all the code of a mod, which has no WIT:

```rust
use rune_mod::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Settings {
    counts: bool,
    speed: f32,
}

#[derive(Serialize, Deserialize)]
struct Hit {
    points: u32,
}

impl Event for Hit {
    const NAME: &'static str = "rmod:event/@alice/enemies/hit";
}

#[derive(Serialize, Deserialize)]
struct Score(u32);

impl Resource for Score {
    const NAME: &'static str = "rmod:resource/@alice/score/score";
}

#[derive(Serialize, Deserialize)]
struct Enemy {
    speed: Option<f32>,
}

impl Component for Enemy {
    const NAME: &'static str = "rmod:component/@alice/enemies/enemy";
}

rune_mod::export!(setup);

fn setup(app: &mut App) {
    app.add_systems(Schedule::Startup, start);
    app.add_systems(Schedule::Update, walk);
    if config::<Settings>().counts {
        app.add_systems(Schedule::Update, (count, show).chain());
    }
}

fn start(commands: Commands, score: Option<Res<Score>>) {
    if score.is_none() {
        commands.insert_resource(Score(0));
    }
}

fn walk(enemies: Query<(Mut<Transform>, Ref<Enemy>)>, time: Res<Time>, config: Config<Settings>) {
    for (mut transform, enemy) in enemies {
        let speed = enemy.speed.unwrap_or(config.speed);
        transform.position[0] += speed * time.delta;
    }
}

fn count(hits: EventReader<Hit>, mut score: ResMut<Score>) {
    for (_, hit) in hits.read() {
        score.0 += hit.points;
    }
}

fn show(score: Res<Score>) {
    println!("Score: {}", score.0);
}
```

### Params

What a function takes says what the system asks for:

| | |
|---|---|
| `Commands` | Spawns entities, and makes resources |
| `Query<D, F>` | `D` is `Ref<C>`, `Mut<C>`, `Entity`, or several as a tuple. `F` is `With<C>` or `Without<C>` |
| `Res<R>`, `ResMut<R>` | The system is not run while there is no such resource. With `Option` around it, it is |
| `EventReader<E>`, `EventWriter<E>` | `read()` gives each event with its entity. `write(e)`, or `write_about(&entity, e)` |
| `Config<T>` | The config. `config::<T>()` is the same in `setup` |

- **`Mut` and `ResMut` are written back** when they go out of scope, and only if they were changed. So looking at a
  value costs no writing.
- **`Ref<C>`, not `&C`** as in Bevy. Values are parsed for the mod, and it has them, so there is nothing to borrow. It
  also keeps lifetimes out of the functions.
- **A type says its name**, by `Component`, `Resource` or `Event`. `#[derive]` for these can come later.
- **A value that does not fit its type ends the system**, with an error that names it.
- **Assets are functions**, as in the interface.
- **`rune_mod::api` has the interface as it is**, for what the library does not cover, such as names that are only known
  when the mod runs.

### Types it has

The library has a type for each common name: `Transform` and `Time` above. They are its own and not those of Bevy,
which would make mods larger and bind them to its version. `Time` has `delta` as an `f32`, as positions are, and
`elapsed` as an `f64`, which stays exact when a game runs for long.

For a type of Bevy, a mod writes its own, with the name `rune:bevy/...`. If the mod changes it, it has to have all
fields: what is left out when a component is set is [as by default](mod-config.md#using-it), not as it was.

### How a system is found again

Each run has a new instance, which knows nothing of what `setup` did in another. Running `setup` again each time to find
out would work, but would read the config each time too.

In place of that, the `id` is **the address of a function** that takes the params out of the list and calls the
system. In WebAssembly that is a place in a table, which is in the file and so the same in each instance. A number
that is not the place of such a function traps.

- **So a system cannot capture anything.** A closure that does is refused by the compiler, with a message.
- **The library turns a number into a function**, which is `unsafe`. It is in one place, and mods have none.

### Where it is

- **`crates/rune_mod`, published as `runeengine_mod`.** What `scribe new` writes depends on it, in place of
  `wit-bindgen` and copies of WIT files.
- **A release of its own.** A new version of the interface is a breaking change of it. Else it changes as it needs to,
  and a mod made with an old one still runs.
- **The WIT is in `mod_host`**, and the library has a copy, which a test compares. Each crate has to
  be whole when it is published.
- **What only Rune has** gets a module of its own in it, `rune`, and not a second library. A mod that does not use
  that does not import `rune:api`, though the library can.
- **Other languages** need nothing of it. They export `setup` and `run` with what their tools make of the WIT.

## How the runtime does it

It is in `mod_host`, and in `bevy_rune`, which knows the mods.

- **Mods are assets**, which `mod_host` loads when `bevy_rune` tells it to. Each starts in the frame after it was
  loaded, so the order in which mods start depends on how long each takes to load. Those that were loaded at the same
  time start in the order of the list. The systems for the start run once, in a schedule of their own.
- **Mods are not loaded again** when their file changes, nor taken away while the project runs. Either would need to
  know what a mod made, and no record of that is kept.
- **Components that only mods know** are registered under their name, and their values are kept as JSON. Those of Bevy
  are found by the path of their type, and go through reflection.

- **Which mod is running**: each is loaded from an asset source of its own, `rmod-<id>`. `bevy_rune` gives `mod_host`
  the config for each, and the loader finds it by the source of the file.
- **Resources** are queries with one component, so that Bevy sees what a system uses as it does now. Those of mods are
  registered under their name, apart from components, and marked as resources for Bevy. Bevy knows nothing else of
  them: there is no type for reflection.
- **Events** are one Rust type, `Messages` of it under a name for each event, each a resource. Two systems that write
  different events can run at the same time. A system of `mod_host` drops old ones when Bevy drops its own. How far a
  system has read is kept next to its queries.
- **Common names** are changed to Bevy's types, and back, before the JSON is read or written. Queries use the
  component of Bevy, so systems of Rune and of mods see the same. `rune:bevy/` is taken off, and the rest is looked up
  as now.
- **Files** are an asset type with a loader of its own. Bevy picks the loader by type when it is given one, so the
  ending of the file does not matter.
- **Names of systems** are only for logs and errors. What is before or after what goes by their numbers.
- **In browsers** the same Rust code does all this. `ts/host.ts` gets the functions and the new kinds of params.
  It no longer has to work out what jco calls the export of a system.

## What was tried

| | |
|---|---|
| A mod reads `Time<()>` by a query, in today's runtime without a window | Yes, with `delta_secs`. There is one result |
| It changes `Time<Virtual>`, by setting what it got with another `relative_speed` | Yes, and Bevy uses it from the next frame on |
| A query for `ButtonInput<KeyCode>` there | No results, as it is not there without a window. With one: not tried |
| A resource without a Rust type in Bevy: made, replaced, changed by a query, removed and made again | Yes, there is never more than one |
| Two events of one Rust type under two names | Yes, they do not mix, and a reader gets each once |
| Events after two updates | Gone. After one they are still there |
| The package, the library and the mod above, built | Yes |
| The mod, run by a small program with wasmtime that has the package without Bevy, each system in a new instance | Yes: all four systems are found by their `id`, get their params and write back what they changed |
| A system whose resource is not there | Is passed over |
| A system that captures something | Does not compile |
| An `id` that is none | Traps |
| A mod that does not use `assets` | Does not import it |
| `assets` in a second package, `rune:api`, used by the same library | Only a mod that calls it imports `rune:api` |

All of it runs in Rune's runtime since, natively and by jco in a browser.

## Steps

Each is of use without the next. Each comes with a mod that is run both natively and in a browser. All are
done.

1. **The base, with config and `rmod:transform`, and the library**: `rmod:api` in place of `wasvy:ecs`, for the
   template of `scribe new`, the examples and the book too. This changes the code of every mod. The later steps add
   kinds of params, for which mods only have to be built again with a new version of the library.
2. **Resources**, in the library too as all that follows, and `rmod:time` in the examples, which turned things by
   frame before.
3. **Events**.
4. **Assets**, with `x-rmod-asset`. The keyword needs nothing of the other steps, and can come before them.

Connecting can be designed after step 3.

## Not taken

- **One package of Rune's**, for everything, as the first form of this had it: every mod would be one for Rune,
  whether it needs to or not, and splitting it later would change all of them.
- **Assets in `rune:api`**, as the second form had it: a mod that reads a data file would be for Rune only.
- **A standard from the start**, with a specification: there is nobody yet to agree with.
- **Bevy's names as the common ones**: another runtime would have to follow Bevy's versions.
- **An exported function for each system**, as wasvy has it: it needs a WIT for each mod, or a macro that makes one,
  and the runtime has to find functions by their names.
- **The `id` as a name**: `run` would have to find the function by it, in a list that the mod keeps next to `setup`.
- **Resources as functions without a param**, `resources.get(path)`: shorter, but Bevy would not know what a system
  uses, and could not run any two systems of mods at the same time.
- **Observers**, which run at once when an event is triggered: one mod would run in the middle of a system of another,
  with a new instance for each event.
- **Events through commands**: they would only be there after the system, and not in the order of writes between
  systems.
- **A handle for each asset**, as a WIT resource: it would be gone after each run, and the asset unloaded.
- **Files through WASI**: paths and errors would be those of a file system, which a browser does not have, and reading
  would wait in the middle of a frame.
- **Extending wasvy's package**: it has the name and the version of another project, whose next one could use the same
  names for something else.

## Open questions

- **The names**: `rmod:api`, `rune:api` and `x-rmod-asset` are not settled. `rune_mod` was the name of a library for
  Rune alone, and most of it is now the base. `rmod`, which would fit, is the crate that reads archives.
- **Whether tools should find out which names a mod uses.** `setup` names them all, so a tool that runs it could tell
  whether a mod needs Rune, and compare that with `[compat]`.
- **Which formats of images** every runtime has to read, and whether `rune` should warn of an image in another one.
- **Scenes and the base**: whether the keys that are `rune.transform` today should be common names too.
- **Who may write what.** The runtime will know which mod calls, so it could refuse to write another's events and
  resources. That needs mods to declare in `rmod.toml` what others may write, as `[accepts]` would.
- **Values other than JSON** for what is large or used often, such as `Transform`. To be measured first.
- **What has changed**, which Bevy's `Changed` tells: without it, a mod looks at everything in every frame.
