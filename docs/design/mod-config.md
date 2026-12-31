# What a mod exposes, and how a project fills it in

Status: draft design. Implemented, but for what [the steps](#steps) say is left, and for
[placing and connecting](#later-placing-and-connecting), which are only sketched. What has to be followed is
in the specifications of [rmods](../../spec/rmod.md) and [rpaks](../../spec/rpak.md) alone. This is why it is
so, and what is to come.

What is said here of wasvy 0.0.11 and Bevy 0.20 is from reading their code. Of that, [how a
config gets to a mod](#passing-them-to-the-mod) and [how it uses an asset](#using-it) have been run.

## Goal

Whoever writes a mod writes code. Whoever makes a game or an app of mods should not have to: they
choose mods, replace assets and edit config files, as text or in an editor made for it.

The core of Rune's format for this is not the rpak, which only carries files. It is the contract
between the two: **what a mod exposes, and how a project fills that in and connects it**.

Before this there was no such contract. The mod of
[`hello_web`](../../examples/projects/hello_web/mods/spinner/src/lib.rs) had its text and its speed
in its code, so changing either took Rust and a build. What was missing:

| | Missing | Here |
|---|---|---|
| 1 | A mod cannot say which values and assets it takes | [The schema](#the-schema) |
| 2 | A project cannot give a mod values | [The config files](#the-config-files), [passing](#passing-them-to-the-mod) |
| 3 | A mod cannot use an asset the project chose | [Assets](#assets) |
| 4 | Mods cannot be placed in a scene or connected without code | [Later](#later-placing-and-connecting) |

This is about 1 to 3. 4 is only sketched, so that 1 to 3 do not get in its way.

## In short

1. A mod has a **JSON Schema** that says what is in its config.
2. A project has a **file** for each such mod: `config/<alias>.toml`.
3. `rune` checks them against the schemas before anything runs, and the mod gets its own as JSON.

```toml
# rmod.toml
[config]
schema = "config.schema.json"
```

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "additionalProperties": false,
  "required": ["background"],
  "properties": {
    "text": { "type": "string", "default": "Hello from a mod" },
    "speed": {
      "type": "number",
      "minimum": 0,
      "default": 1.2,
      "description": "Radians it turns each second"
    },
    "background": { "type": "string", "x-rune-asset": "image" }
  }
}
```

```toml
# config/spinner.toml of the project
text = "Welcome"
background = "sky.png"       # assets/sky.png
```

"Config" is what the author of a project writes. "Settings" is kept free for what a player changes,
such as the volume (see [open questions](#open-questions)).

## The schema

`[config]` in `rmod.toml` says that the mod takes a config. `schema` names a file in the mod's
directory, by a relative path as `entry` does.

**A mod has one config**, so there is one place to look, and one schema that says all that can be
changed about the mod. Several files for one mod were considered, and
[can still come](#open-questions).

- **JSON Schema**, not a few types of our own in `rmod.toml`: a mod may take many values, nested, in
  lists, or some only when others are given. A language of ours would grow towards the same thing,
  without the editors, checkers and generators there are for JSON Schema.
- **A file of its own**: a large schema in `rmod.toml` would bury the rest, and tools write JSON.
- **Draft 2020-12**, and only that, so that every tool of Rune reads a schema the same way.
- **`$ref` only within the file** (`#/$defs/...`). Nothing is fetched: a mod has to work offline, and
  checking one that anyone published must not make requests.
- **The top is an object**, since a TOML file is one.

What is accepted exactly is in the [specification](../../spec/rmod.md#config-schemas). Where
the above left room, it is the stricter of two ways, as published versions stay for good and more can
be allowed later:

- **`$schema` is required**, so that editors read the file as Rune does.
- **Patterns have no look-around or backreferences.** Without them, checking takes time linear in the
  text, so no published pattern can make a check hang.
- **Keywords that a runtime has reserved are refused until they mean something.** Otherwise mods
  published before could have one with a mistake in it. The format of rmods knows no runtime, so `rmod`
  is given them: by the tools of Rune, that they start with `x-rune-`, and that
  [`x-rune-asset`](#assets) is the only one there is. Those of other runtimes, `x-<name>-...`, are left alone, as
  `[runtime.<name>]` is. What starts with `x-rmod-` is of the format itself, which has
  [one so far](#items-that-only-the-project-decides).

### Written from code

An author should not write a value down twice, in the schema and in the code that reads it. In Rust,
[schemars](https://graham.cool/schemars/) makes the schema of the struct that serde reads:

```rust
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default = "default_speed")]
    speed: f32,
    background: String,
}
```

An example of the crate, `examples/config_schema.rs`, prints it, and `scribe build` runs that and writes
the file. So scribe knows nothing of schemars or how a crate is laid out, and what is published is a
plain file, which people can review and which other tools read without Rust. The example runs outside of the
runtime, as the `build.rs` of a crate does. Other languages have such tools too, and the schema can always be
written by hand.

### Defaults

`default` in JSON Schema is a note for people and editors: checking does not put it in, and with
`anyOf` or `if` it is not even clear which would apply. So Rune does not fill in defaults either.
**The mod gets only what was written**, by the project or by
[mods that depend on it](#mods-that-mods-depend-on), and its own code has the defaults, as
`serde(default)` above.

### In packages

An rmod held exactly `rmod.toml` and the entry before, and this adds the schema:

- The content hash covers it, as [one file more](../../spec/rmod.md#the-content-hash). **Mods without one
  keep their hash.** What a mod passes to its dependencies is in `rmod.toml`, which is hashed
  already.
- In an rpak it is in `mods/<alias>/`, as in the mod's directory, so a project can still be checked
  offline.
- The registry shows what a mod's config can have on its page, without running the mod. It keeps the schema next to the
  manifest, so as not to unpack an archive for each page.

### Versions of a mod

The schema is part of a mod's interface. By semantic versioning:

- **Compatible**: every config that was valid still is, such as with a new optional value.
- **Breaking**: some are not any more: a value removed, renamed, newly required or more limited. Only
  limits that [a dependency had anyway](#when-the-two-schemas-differ) are not.
- **Leaving an item to [the project alone](#items-that-only-the-project-decides) is breaking**, if it was not
  before: a mod may write it already. No longer doing so is not.
- **Passing a dependency an item it did not pass before is breaking too**: another mod may
  [write that item](#one-writer-for-each-item) already. No longer passing one is not.

Whether one schema allows all that another did cannot be decided in general, so no tool can promise
it. `scribe publish` could warn of the simple cases, but does not yet.

## The config files

`config/<alias>.toml` in the project. The alias is the key the project gives the mod in `[mods]` of
`rune.toml`, not the mod's own name, though the two are often alike:

```toml
[mods]
physics = "@alice/physics@1.2"          # config/physics.toml
physics2 = "@bob/physics@>=1.2, <2"     # config/physics2.toml
```

- **By alias, not by name**: mods called the same in different scopes get different files, an alias
  has no `/` or `@` to keep out of a file name, and rpaks name the directories of mods by it too.
- **Changing an alias means renaming its file.** One that is left behind is an error, not ignored
  (see [checking](#checking)).
- **Files**, not tables in `rune.toml`: there may be many values, and `rune.toml` stays
  the list of what a project is made of. It does not change at all.
- **By convention, not configured**: the file of a mod is found without looking anything up.
- **`config/`, not `.config/`**: it is part of the work, and what its author edits most. Hidden
  directories are not shown by many file managers, hidden files are left out of `assets` in rpaks,
  and `.config/` in a project is mostly for the settings of development tools. What `rune` itself
  makes goes in `.rune/`, which neither Git nor rpaks take.
- **A file may be missing** if the mod does without. It then counts as an empty one, which fails
  if the schema requires something that no mod passes. A project only writes what it changes.
- **They belong to a mod in a project, not to an entity**, and a project cannot have the same mod
  twice. Two spinners with different speeds are a list in the mod's own schema, or a matter of
  [placing](#later-placing-and-connecting).
- **They are not secret**: they are in the rpak, and every mod can read them.

How the files are written and packed is in the [specification](../../spec/rpak.md#configs).

### Mods that mods depend on

A mod can depend on others (`[dependencies]` in `rmod.toml`), and those can take a config too. Who
takes a mod for its enemies should not have to know of the pathfinding below it, let alone configure
it. So **a project only writes the configs of the mods it takes itself**, and each mod configures those
it depends on:

```toml
# rmod.toml of @alice/enemies
[config]
schema = "config.schema.json"          # has `path_limit` and `smooth`

[dependencies]
ui = "@bob/ui@1.0"                     # nothing to pass

[dependencies.pathfinding]
package = "@bob/pathfinding"
version = "1.2"

[dependencies.pathfinding.config]      # values the mod decides
max_paths = 100
diagonal = false

[dependencies.pathfinding.bind]        # its item = the item of the mod's own config
max_paths = "path_limit"
smooth = true                          # the item of the same name
```

```toml
# config/enemies.toml of the project
path_limit = 200
smooth = false
```

The pathfinding gets `max_paths = 200`, `smooth = false` and `diagonal = false`. The project sees
`path_limit` and `smooth`, and nothing else.

- **`config`** has values the mod decides, written as in a config file of the dependency. **`bind`**
  ties an item of the dependency to one of the mod's own config, and so passes on what the mod itself
  was given. An item can be in both: what is in `config` then counts if nobody wrote the other.
- **`bind` goes one way**, from the mod to its dependency. Nothing comes back.
- **What a project can change is what the mod's own schema has**, under a name, with a description
  and within limits that the mod's author chose. There is no way to open the config of a
  dependency as such, which would make it part of the mod's interface.
- **The dependency can be replaced** by another, or by code of the mod's own, without breaking any
  project: `path_limit` stays, and only where it goes changes.
- **Only for its own `[dependencies]`**, not for those of others. Those in turn pass on what they were
  given, so configs are worked out from the project downwards. Mods that depend on each other in a
  circle cannot pass on values along it, but can have some of their own for each other.
- **`bind` copies, it does not compute.** Twice a value, or one of two, would be the beginning of a
  language. Both sides may name a table or a list, which is passed whole.
- **`config` cannot name assets**: a path in it would be one in the assets of a project the mod knows
  nothing of. `bind` can pass on one that the project chose, where both schemas mark it with
  `x-rune-asset`.
- **In `rmod.toml`, not in code**, so that it can be checked before anything runs.

What an item is bound to is written in one way only:

| The item of the mod's own config | Written |
|---|---|
| At the same path | `smooth = true`, `layers.water.depth = true` |
| At another | `max_paths = "path_limit"`, `layers.water.depth = "water.depth"` |

- **`smooth = "smooth"` is an error**, which says to write `true`. So a string always means that the
  path differs, and a name cannot be mistyped where it is the same.
- **`true` is not the value.** `smooth = true` in `bind` passes on whatever `smooth` is, while in
  `config` it sets it to true. Editors can show which is meant, a diff cannot, but it soon becomes
  familiar, since every `bind` is written so.
- **Any other value is an error**, `false` too: an item that is not bound is left out. Tables only lead
  to the items in them.
- To allow the name as well one day breaks nothing.

This is how a function passes some of its arguments on to another that its caller never sees, and
how modules of Terraform pass on their variables.

A dependency is mostly a string, and TOML cannot add a table to a string. So one that is
given a config is written as a table:

- **`package` is the name of the mod and `version` the versions that will do**, as in Cargo.
  `ui = "@bob/ui@1.0"` is short for `ui = { package = "@bob/ui", version = "1.0" }`.
- **Without `package`, the key is the mod's own name**, as it is in `physics = "1.2"`. `version` is
  always required.
- **`bind` is next to `config`, not in it**, where it would be a name that no mod could use for an
  item of its own, though one for keys or addresses may well want it. Nothing in `config` has a
  meaning to Rune, so more can be added next to it later.
- **With the dependency, not in a table of its own**, such as `[dependency-config.pathfinding]`: that
  could name a dependency there is not, or stay behind when one is removed.
- `[mods]` in `rune.toml` has a `version` that means the same. It could take `package` too, so that
  both files are written alike, but nothing here needs it.

### When the two schemas differ

`bind` ties two items that each have a schema, and the mod's own may allow what the dependency does
not: `path_limit` up to 1000, say, where `max_paths` takes 500 at most. A project that writes 800 did
nothing wrong. **It is for the mod's author to allow no more than the dependency takes**, and for the
tools to say so before a project finds out.

| | The mod's author, publishing | The project, before it runs |
|---|---|---|
| No value fits both, such as text and a number | **Error** | |
| A value in `config` does not fit | **Error** | **Error** |
| Some values fit only the mod's own schema | Warning, in the cases that can be told | **Error**, if such a value is written |
| The dependency requires an item that the mod does not give it for sure | Warning | **Error**, if it is not written |
| The dependency allows more | Nothing: the mod may be stricter | |

```text
error: config/enemies.toml: `path_limit`: 800 is greater than the maximum of 500, for
         `@bob/pathfinding`, which gets it as `max_paths` through `@alice/enemies`
```

- **Only simple cases can be told when publishing**: types, limits of numbers and lengths, and lists of
  allowed values. Whether one schema allows all that another does cannot be decided in general, so
  the rest is left to the check of the value itself, which is always exact.
- **A warning, not an error**, since most values work, and since the dependency is a range of
  versions: scribe compares with the newest one that will do, and others may allow less or more.
- **The value is never changed to fit**, such as 800 to 500. The project would run with something
  nobody wrote.
- **The error names both**, the item the project can change and the mod that has to be mended. The
  project can go on with a value that fits until then.
- **The limits are not taken over from the dependency by themselves.** What a project may write would
  then depend on the version of a mod it does not see.
- **Mending it is not breaking.** Values that are no longer allowed never worked, as long as no version
  in the range took them.

### Which mods a project configures

Those in its `[mods]`. A project may use the pathfinding itself, besides having `enemies` that depends
on it. It then names it in `[mods]` and writes `config/pathfinding.toml` as for any other mod, but has
no more say than `enemies`: [what that passes](#one-writer-for-each-item) cannot be changed.

Scribe [picks the others by itself](#picking-them), so that a project need not know of them. If one requires
something that no mod gives it, the project has to name it in `[mods]`, to write that. The error says so.

### Picking them

A project has one version of each mod, whoever depends on it. Two would each have their own systems and
components of the same names, and which one a third mod works with would be chance.

- **Scribe searches for versions that fit together.** It starts with the newest of each, and tries older ones
  where a requirement is not met. What `rune.lock` pins comes first, so that adding a mod changes no other
  unless it has to.
- **It says which requirements do not agree**, and of which mods, if there are none. The project can then
  name the mod in `[mods]`, use other versions, or do without one of them.
- **An answer is found if there is one**, as for Cargo. Taking the newest and giving up if it does not fit
  would be simpler, but would fail for projects that can run. The search is cut off when it takes too long,
  since registries have what anyone published.
- **It is a crate without I/O**, `scribe_resolver`, which can be tested against trying everything. PubGrub, which
  Cargo is moving to and `uv` uses, explains failures better, but its crate is under a license that ours are not to
  depend on.

**A mod that the project does not name has no alias.** Its own name stands in for it everywhere:

| | |
|---|---|
| `rune.lock` | Its own name, as for all mods |
| In an rpak | `deps/<name>/`, such as `deps/@bob/pathfinding/`. Apart from `mods/`, where a mod with a bare name could have the alias of another |
| `id` in the list of mods | One made of it, such as `bob-pathfinding`. Runtimes only take lowercase letters, digits, `_` and `-` there, and only show it in messages. If a project uses that as an alias, a number is added |

Making up aliases for them was the other way. They would be written nowhere, change when a project takes
that alias itself, and have to be known to whoever reads an rpak.

### One writer for each item

A mod is in a project only once, so all that depend on it share one config. **Each item of it may be
written by one of them only**: by one mod, or by the project.

| | |
|---|---|
| Two mods write different items | Fine, the config has both |
| Two mods write the same item | **Error**, even if the values are equal |
| A mod and the project write the same item | **Error**, as well |
| One mod has the same item in `config` and in `bind` | Fine, it is one writer |

```text
error: `@alice/enemies` and `@carol/vehicles` cannot be used together:
         both write `max_paths` of `@bob/pathfinding`
```

```text
error: config/pathfinding.toml: `max_paths` is already written by `@alice/enemies`
```

- **There is no order**, in which one would win over the other. A mod would then run with a value it
  did not choose, and be subtly broken.
- **Equal values are no exception.** They may be equal by chance, and an update of either mod would
  then break a project that worked.
- **It can be told from the manifests alone**, whatever the values are, since an item in `bind` counts
  as written even if nobody gave it a value. So `scribe install` says so as soon as the mods are known. A
  registry could too, before one is added, but does not yet.
- **It can be relaxed later, not tightened.** To allow equal values one day breaks nothing.
- **Tables are not items, what is in them is.** Two mods can each write a value in the same table. A
  list is one item. What `bind` names is written whole, with all below it, since what will be in it is
  not known before.

What it costs is that such a project cannot be repaired by its author, who has to do without one of
the mods. It is the authors of mods who can avoid it, [below](#what-belongs-in-a-config).

The items are then put together and **the result is checked against the schema**, not each part, since
a part may lack what is required. Items nobody wrote are left to the defaults in the mod's own code.

Errors name the file and the item that somebody wrote, also where a mod passed it on. `rune config show`
prints the result with where each value is from. It does so for configs that are not valid too, which is
when one looks for that, and then says what is wrong with them:

```text
# @bob/pathfinding
diagonal = false  # @alice/enemies
max_paths = 300   # config/enemies.toml: path_limit, through @alice/enemies
```

### Items that only the project decides

A mod can fix a value of one it depends on, and the project cannot see that, let alone change it. That is the point
of `config` for most values, but not for all: which server a game talks to, or whether it sends statistics, is for
the project to say. So the mod that takes the value can say so of an item, with
[`x-rmod-project-only`](../../spec/rmod.md#items-that-only-the-project-decides) in its schema.

```text
error: only the project can decide `server_url` of `@bob/net`, but `@alice/chat` writes it
```

- **The mod that takes the value decides**, not those that use it: it knows what the value is for, and it is
  there whoever uses it.
- **Passing on is allowed, and not required.** With `bind`, a project finds the item in the config of the mod it
  knows. A mod that does not pass it on leaves it to the project, which names the other in `[mods]`.
- **It is followed to who wrote it**, not only checked at the mod next to it. Otherwise a mod could fix the item of
  one in between that passes it on, whose author may not have marked it. `scribe publish` warns that author.
- **A value for when the project writes none is refused too.** The project would not know that it was asked. The
  rule then does not depend on what the project writes, so `scribe install` tells before anything is configured.
- **The keyword is of the format, not of Rune.** Who writes what is the same for every runtime. `x-rmod-` is
  reserved for more like it.
- **It is only allowed where it is certain which item it is about.** Under `anyOf` or `if`, that would depend on
  the values, and a rule that is meant to be relied on must not be passed over in a case that a tool does not
  see. In `$defs`, it would depend on what refers there. More places can be allowed later.
- **It is no protection against code.** A mod can still do as it likes with what it is given, and use another
  server. It keeps honest mods from deciding what is not theirs.
- **It has to be there before a public registry opens**: a `rune` from before does not know the keyword, and
  ignores it.

### What belongs in a config

Two mods that share a third have the problem of multiple inheritance, where two classes have one base
in common. The way out is the same as well: not to share. **A config is for what there is once in the
whole project. What can differ by user belongs in components.**

| | For | Such as |
|---|---|---|
| Config | One value for the whole project | Gravity, a language, whether to draw debug lines |
| Component | A value for each entity | The speed of an enemy, the grid a vehicle finds its way on |

Say the pathfinding needs the size of a grid. In its config, only one mod could write it. From a
component, `enemies` can put 32 on its entities and `vehicles` 64 on theirs, with nothing to share:

```rust
commands.spawn(&[component("pathfinding::Grid", json!({ "size": 32 }))]);
```

- **Mods can do this today**: components they define are known by their name, to other mods too.
- **When in doubt, a component.** Whether two users could ever want different values is the question to
  ask.
- A config can still have the value for entities that do not say otherwise.
- **A mod made for other mods should require nothing in its config.** Each mod that depends on it
  would have to write what is required, so no two of them could be in one project. `scribe publish`
  cannot tell which mods are made for others, so this is for the book.
- **A mod should pass on only what it needs to.** Every item it writes is one that no other can.
- What a component takes cannot be declared yet, nor written by a project without code. That comes
  with [placing](#placing), so until then a mod may need a config where a component would be right.

### Schemas that rarely conflict

Features of Cargo are also asked for by many and put together, but never conflict, since they can only
add. Values cannot all be like that, but an author can write a schema so that most of what others
write only adds. This is advice for the book, not a rule that is checked.

**Where several mods may each add something, take a table by name, not a list:**

```toml
# A list is one item, so only one mod can write it
layers = ["ground", "water"]
```

```toml
# Two mods can each add a layer
[layers.ground]
depth = 0

[layers.water]
depth = 3
```

- In the schema, that is an object whose `additionalProperties` is the schema of one entry.
- **A project can add to an entry of a mod**: `enabled = false` in `[layers.water]`, if the schema has
  that and the mod does not write it itself. In a list it could change nothing.
- **Entries need a way to be turned off**, such as that `enabled`. They cannot be taken away, since
  TOML has no `null`.
- **A table has no order.** Where it matters, an entry takes a number to sort by, such as `order = 10`.
- **A list is right** where it is one value that only makes sense whole, such as the points of a path.

### TOML only

Config files are TOML, as `rune.toml` and `rmod.toml` are. YAML was considered, for its deep nesting
and long lists, which are tedious in TOML. It is left out for now:

- **Adding YAML later breaks nothing**, while taking it away would break projects. It can wait until a
  real config is painful in TOML.
- **TOML is there already**: `toml` reads it, and `toml_edit` changes values and keeps comments. For
  YAML, `serde_yaml` is no longer maintained, so one of its successors would have to be picked.
- **YAML has more surprises**: unquoted text can become another type, and aliases can expand to huge
  documents, which has to be limited in rpaks from anyone.
- TOML 1.1, which the `toml` crate here reads, allows line breaks in inline tables. That takes away
  some of the pain of nesting.
- If a config is large because it lists what is in a level, the answer is
  [placing](#later-placing-and-connecting), not another format.

What a schema describes is JSON's data model, and the mod only ever sees JSON. The format of the file
is between `rune` and the project's author, so **a mod has no say in it**. Should YAML come, it is
allowed for every mod and the project's author picks: a mod that required it would make projects mix
formats by which mods they use.

What becomes of dates, and of numbers that JSON does not have, is in the
[specification](../../spec/rpak.md#configs).

### Checking

| Where | What it checks |
|---|---|
| `scribe publish`, the registry | The schema itself, by [all that is specified](../../spec/rmod.md#config-schemas) |
| The same, for `bind` | That it is [written as it should be](#mods-that-mods-depend-on), and that the mod's own schema has what it names, as far as can be told |
| `scribe publish` | That the [two schemas of a `bind`](#when-the-two-schemas-differ) fit, in simple cases |
| `scribe install`, `rune run` and `rune pack` | That no [item has two writers](#one-writer-for-each-item) among them |
| `scribe publish`, `scribe install`, `rune run` and `rune pack` | That mods leave to the project [what only that decides](#items-that-only-the-project-decides). When publishing, only for direct dependencies |
| `rune run` | That again, and the project's configs, before a runtime starts |
| `rune pack` | The same, and that the assets are in the package |
| A text editor | The project's own values, [as they are typed](#writing-one) |

A file for an alias that is not in `[mods]`, or for a mod that takes no config, is an error too:
most likely its name is mistyped. So is anything else in `config/`, such as `spinner.yaml`, but for what
systems leave behind.
Errors name the file, the value and the mod:

```text
error: config/spinner.toml: `speed`: "fast" is not of type "number", for `@alice/spinner`
```

The [`jsonschema`](https://docs.rs/jsonschema) crate checks draft 2020-12. Its default features fetch
`$ref`s over HTTP and from files, and are off. It does not look at definitions that nothing refers to,
so `rmod` refers to all of them. Schemas come from anyone, so their size, their depth and the time
their `pattern`s take need limits, as unpacking archives has.

### Writing one

- **Completion**: text editors complete and check TOML by a schema that a first line
  `#:schema <path>` names. Mods are in the store of each machine, so `rune run` and `rune pack` copy the
  schemas to a fixed place in the project that Git ignores, such as `.rune/schemas/spinner.json`. They do so
  before they check the configs, so that an editor helps to correct one. Both Taplo and Tombi, the usual
  language servers for TOML, complete and check by draft 2020-12, but Taplo does not look at `prefixItems`.
- **A start**: `rune config new <alias>` writes a mod's file with every value of its schema, its description
  and default as comments. It leaves all of them out, as a default that is written down no longer changes with
  the mod.
- **A form**, which is not there yet: an editor for people who do not write text makes a field for each value of the common
  kinds, and shows the rest as text. JSON Schema can say more than any form can show, so authors who
  want a good form have to keep to the simple parts.

### Editing `rmod.toml`

`rmod.toml` has [a JSON Schema of its own](../../spec/rmod.schema.json), which text editors complete and
check it by, as they do configs. `scribe new` writes the first line that names it.

- **At an address**, <https://dist.runeengine.org/schemas/rmod.schema.json>, not copied into the project as those of
  configs are: it is the same for every mod, and an editor finds it in a clone in which nothing was run yet. The
  address [redirects](releasing.md#the-domain) to the file on `main`, and stays if that moves. An editor that has never been
  online does without.
- **It never refuses what `rmod_manifest` reads**, which a test checks. It lets some mistakes pass that this refuses.
- **It knows no runtime**, as the format does not, so it does not complete `rune` in `[compat]`.
- **It is that of `main`**, so it can be ahead of the `scribe` someone has. Once the format has versions, each can
  have one.

What takes other files to know, it cannot say: that the mod's config has the item that `bind` names, or what the
config of a dependency can have. `scribe publish` checks both, and `rune run` too. A language
server could say so earlier, by the same code, and show what a `true` stands for. There is none yet.

## Passing them to the mod

The front reads the files, works out the config of each mod, checks it and writes it as JSON, next to
the list of mods. The runtime only passes those on, so it knows neither schemas nor TOML configs. The
list of mods in the [contract](toolchains.md#front-to-runtime-contract) gets the mod's own name and
that file:

```toml
[[mod]]
id = "spinner"
name = "@alice/spinner"
version = "1.2.0"
dir = "/home/me/.rune/mods/..."
entry = "spinner.wasm"
config = "/home/me/.rune/cache/runs/.../config/spinner.json"
```

- **Only for mods that have a schema.** Runtimes made before this refuse a list with fields they do not
  know, so projects without such mods still run there. For one with such a mod that is right: it
  would run on without what the project says.
- **Files next to the list**, not in it, so that the list stays short and one to read.

The runtime then spawns, before it loads any mod, one entity for each mod that has a schema. It has
one component, that no Rust type stands behind and that wasvy keeps as JSON, named
`rune:config/<the mod's own name>`. The mod asks for it as for any component:

```rust
const CONFIG: &str = "rune:config/@alice/spinner";

spawn.add_query(&[QueryFor::Ref(CONFIG.to_owned())]);
```

- **Nothing changes in the interface of mods**, nor in wasvy. The browser runs mods with the same
  components, so it needs only the same entities. There the worker makes the JSON, of the files in the
  rpak, by the same code as the front.
- **By the mod's own name**, since it cannot know its alias. A project has each mod once, so the
  name is enough.
- **It can change while running**: an editor that replaces the component changes what the mod sees
  the next time its system runs.

### Large configs

wasvy makes a new instance of the mod for each run of a system, so a mod cannot keep a config it has
parsed. A system that asks for it in `Update` parses all of it every frame, which is fine for ten
values and not for thousands.

Such a mod should read it once, in `ModStartup`, and put what its systems need in components of the
entities they work on. It then misses changes made while running, unless it looks for them.

### Other limits

- **`setup` cannot read a config**, since it has no queries. Which systems a mod has cannot depend
  on it; a system can return early instead.
- **Any mod can change it while running**, by asking for the component with `Mut`, also that of a mod
  it does not depend on. What is hidden before the start is not protected after it (see
  [open questions](#open-questions)).

### Other ways, not taken

- **A function of the host**, `config.get()`: nicer to call, but wasvy links all mods with one linker
  and does not tell a function which mod calls it. It would take a change there. A mod that imports
  it also fails to load in a runtime without it. Worth another look if wasvy gets it.
- **Environment variables or files**, through WASI: wasvy makes the WASI context itself, with neither,
  and takes no other.
- **An argument of `setup`**: its signature is wasvy's, and what it keeps is gone by the next run.

## Assets

### Choosing one

An asset in a config is a string: a path in the project's `assets`, with `/`, that cannot lead out of
it. Replacing the file, or naming another, replaces the asset. The schema marks such a string with a
keyword of ours, whose value says what the file has to be:

| `x-rune-asset` | Files |
|---|---|
| `"image"` | What the runtime's `image_formats` reads: PNG, BMP, GIF, JPEG and WebP |
| `"file"` | Any |

Tools that do not know the keyword see a string. Rune checks that the file is there, and its kind by
its ending only. `rune pack` also checks that the file is not left out of the rpak. It works at any depth, so a list of enemies can have an image for each. More
kinds come with what the runtime can load: fonts, sounds and 3D models are not there yet. The exact
rules are in the [specification](../../spec/rmod.md#keywords-of-runtimes).

### Using it

The path alone is of little use: a mod cannot make a `Sprite` of it. Components pass between a mod
and Bevy as JSON, and the image of a `Sprite` is a `Handle<Image>`, which does not go through JSON
as wasvy converts it by itself.

Bevy has what is needed. `HandleDeserializeProcessor` reads a handle from a path and starts loading
the file, and `HandleSerializeProcessor` writes it back. wasvy takes another codec, with
`with_codec`. Rune gives it one that is `JsonCodec` with these two and the asset server:

```rust
component(SPRITE, json!({ "image": { "Path": config.background } }))
```

- Again nothing changes in the interface of mods, and it works for every component with a handle, not
  only for what a config names.
- **It covers only assets that Bevy registers for reflection.** `Image` is. `Font` is not in 0.20,
  so fonts need something else.
- **A component can leave out its other fields**, as above, if it has a default, as `Sprite` does.
- **Reading a component whose asset is of no file fails**, such as an image that was drawn while
  running. JSON has no way to say which it is, and a mod that sets the component again would lose it.
  One without any asset, such as a `Sprite` that is a plain color, passes.
- A mod can name any path, not only one from its config. Bevy refuses those that lead out
  of the directories it reads assets and mods from.

### What is left out

- **Default assets.** An rmod holds no assets, so a mod cannot bring an image for when the project
  names none. Packing assets in rmods is a change of its own. Until then the schema requires such a
  value, or the mod does without.
- **Reading a file's contents**, such as a table of items or a dialog. A mod gets handles, not bytes,
  and has no file system. It could become a kind `"data"`, whose contents the runtime passes as it
  does the config.

## Compatibility

- **A mod with a schema, or that configures a dependency, is refused by every `scribe`, `rune` and
  registry from before this**, since `rmod.toml` does not accept tables it does not know, nor
  dependencies that are tables. This is good: they would run it without its config.
- **rpaks with `config/` are refused by them too**, as any file they do not expect.
- **Runtimes from before this refuse the new list of mods.** Until 1.0 the contract may change in this
  way. The front writes the new fields only for mods with a schema, so that other projects
  still run.
- **It should be settled before a public registry opens.** Published versions are never replaced, and
  the schema is in the content hash, so one in an old form stays for good.

## Later: placing and connecting

With configs alone, a project can only change what the author of a mod thought of. Two things go
further. Neither is designed; this is how they would fit.

### Placing

"Three enemies here, one of them faster" is about entities. A mod would have schemas for its
components, as it has one for its config:

```toml
[components.enemy]
schema = "enemy.schema.json"
```

A scene, a file in `assets`, would then list entities with their values, checked by the same function
and shown by the same editor.

What the scene's file is, is open. Bevy's own format (BSN) is preferable to one of ours if its files
can be loaded by then and can hold components that no Rust type stands behind.

### Connecting

"When the button is pressed, open the door", with a button and a door of different authors, takes
events that mods declare, and a project that joins them:

```toml
# rmod.toml of the button
[emits.pressed]

# rmod.toml of the door
[accepts.open]

# rune.toml
[[connect]]
from = "button.pressed"
to = "door.open"
```

wasvy has no events for mods, so how they travel is open, and so is which button and which door,
once there are several.

## Steps

Each is of use without the next.

1. **Try the codec** (done): a mod that shows a `Sprite` from a path.
2. **A schema in mods** (done): `[config]` in `rmod.toml`, and the schema in archives and the content
   hash, checked by `scribe publish` and the registry.
3. **Configs in projects** (done): `config/<alias>.toml`, the check in `rune run` and `rune pack`, and rpaks
   that hold them. `rune run --web` checks values when it starts, not each time the page is reloaded.
4. **Pass** (done): the list of mods, the entities, and `hello_web` with its text and speed in a config.
5. **Assets** (done): `x-rune-asset`, with the codec of step 1. `hello_web` has an image in its config.
6. **Dependencies of mods** (done): [picked by scribe](#picking-them) without being in `[mods]`.
7. **Configs of dependencies** (done): dependencies as tables, with `config` and `bind`, and one writer for
   each item. `rune config show` prints the result. The registry does not show conflicts yet.
8. **For people** (done): [completion and a file to start from](#writing-one),
   [schemas from Rust structs](#written-from-code), and the config on the registry's pages. [help with
   `rmod.toml`](#editing-rmodtoml) too. Not yet: a form, and a language server.
9. **Items for the project alone** (done): [`x-rmod-project-only`](#items-that-only-the-project-decides).

Placing and connecting get a design of their own after that.

## Open questions

- **Configs that mods cannot change**: a mod should only read its config, and no other's. Whether
  that can be had without a change to wasvy has not been looked into.
- **Several files for one mod**, should one get too long. `config/<alias>/` is free for that.
- **Equal values from two writers**: whether refusing them gets in the way in practice.
- **Settings for the player**, such as volume, changed while playing and kept between runs. They
  could have a schema in the same way, but are stored elsewhere.
- **Other languages**: `title` and `description` in a schema are one string each. An editor for people
  who do not program will want translations.
