# Connecting what a project places

Status: draft design. Mods can declare signals and actions, the first of [the steps](#steps). Nothing can join them
yet, but [a way for them to travel](#what-was-tried) was tried.

It was written when mods had the interface of wasvy, which has no events. They now have
[one of Rune's own](mod-api.md), with [events](mod-api.md#events), and the names of components of mods start with
`rmod:component/`. Whether signals and actions should be events, [as was thought there](mod-api.md#connecting), is to be
decided before the second step. What a project and a mod write does not depend on it.

"When the button is pressed, open the door", with a button and a door of mods whose authors do not know each other,
and without code. The project [places](placing.md) both, and says which button opens which door. That is
[declared](concept.md#what-follows-for-the-design), like all else that a project writes.

## In short

1. A mod says in `rmod.toml` which **signals** its components give, and which **actions** they take.
2. A scene joins them: `on` of an entity says what happens when one of its components gives a signal.
3. `rune` checks that all of these exist before anything runs.
4. The runtime passes them on, as components. Nothing changes in the interface of mods, nor in wasvy.

```toml
# rmod.toml of @alice/ui
[components.button]
schema = "button.schema.json"
signals.pressed = {}
```

```toml
# rmod.toml of @bob/castle
[components.door]
schema = "door.schema.json"
actions.open = {}
actions.close = {}
```

```toml
# scenes/main.toml of the project, which calls them `ui` and `castle`
[[entity]]
mods.ui.button = { label = "Open" }
on.mods.ui.button.pressed = [{ to = "gate", do = "mods.castle.door.open" }]

[[entity]]
name = "gate"
mods.castle.door = {}
```

## Declaring them

- **They belong to a component**, as it is the button that is pressed, and the door that opens. So a project sees in
  one place what it can do with a component, and an entity without a door cannot be told to open it.
- **Each is a table**, which can be empty. `description` says what it is for, which text editors and registries show.
  [`schema`](#values) is for later. So there is room for more without a new form.
- **Names are bare names**, as those of components. A component can have as many as 64 of each.
- **They are part of the contract of a mod**, as its schemas are. Taking one away breaks projects, so it takes a new
  version, as for any breaking change.

Two words, and not one such as "events" for both: a signal says what has happened, an action what should be done. Only
the project knows that one leads to the other.

## Joining them

`on.mods.<alias>.<component>.<signal>` is a list of what happens, each a table:

| Key | |
|---|---|
| `do` | `mods.<alias>.<component>.<action>`, as the path that the component has in a scene |
| `to` | The `name` of an entity in the same scene. Without it, it is the entity itself |
| `with` | [Values](#values) for the action, later |

- **At the entity that gives the signal.** Where the button is placed is also where one looks for what it does, a copy
  of it does the same, and it needs no name.
- **A list**, since one button can open two doors. All of them get it in the same frame, and mods cannot count on an
  order.
- **`on` mirrors the components**, `on.mods.ui.button` next to `mods.ui.button`. So editors complete it in the same
  way, and a runtime can have signals and actions of its own, such as `do = "rune.<component>.<action>"`. Rune has
  none so far.
- **`on` is in the format of rpaks**, as `name` and `scene` are. It joins what the formats of mods and projects have,
  and any tool can check it. How it travels is up to the runtime.

### Which entity

**`to` looks in its own scene only.** A scene that is there ten times has ten gates, and each button opens the one
that was placed with it. Names are there once in a scene, so there is no question which is meant.

It does not reach into a scene that is placed in this one, nor out of it. For out there are [actions of a whole
mod](#actions-of-a-whole-mod), for in [nothing yet](#open-questions).

### Actions of a whole mod

Fifty coins are in the scenes of five levels, and each adds to one score. The score is no entity that a coin could
name: it is in another scene, or in none. So a mod can take actions itself, without a component:

```toml
# rmod.toml of @carol/score
[actions.add]
```

```toml
[[entity]]
mods.items.coin = {}
on.mods.items.coin.taken = [{ do = "mods.score.add" }]
```

Without a component in it, `do` is for the mod, and `to` is an error. It works from any scene, since a project has
each mod once.

A mod gives no signals itself. There would be no place to write `on`, and a component that the project places, such as
a timer, does the same.

### Values

"A coin of five points" needs a value to go along. The project writes it, and the mod that takes the action has a
schema for it, as for everything that a project fills in:

```toml
[actions.add]
schema = "add.schema.json"
```

```toml
on.mods.items.coin.taken = [{ do = "mods.score.add", with = { points = 5 } }]
```

It is checked as the values of a component are, assets included.

**What the sender knows does not come along**, such as how hard something was hit. The two authors do not know each
other, so what one calls `force` the other calls `damage`, and the project would have to say how to make one of the
other. That leads to a small language. It is left until something shows that it is needed.

## Checking

Where [scenes are checked](placing.md#checking), by `rune run` before a runtime starts and by `rune pack`. An error
says what there is instead:

```text
error: scenes/main.toml: entity 1: `on.mods.ui.button.pushed`: `@alice/ui` has the signal `pressed` for `button`
error: scenes/main.toml: entity 1: `on.mods.ui.button.pressed`: no entity in this scene is called `gaet`
error: scenes/main.toml: entity 1: `on.mods.ui.button.pressed`: entity 2 ("gate") has no `mods.castle.door`
```

- **The entity has to have the component** of the signal, and that of `to` the one of the action, in the scene. What
  mods add while running is not known here.
- **Circles are allowed**: two lamps that switch each other on are not a mistake that `rune` could tell from a clock.
  Each step takes a frame, so nothing hangs.
- **The [schema for editors](placing.md#writing-one)** has `on` with what the project's mods have, and all actions for
  `do`. That an entity has the component is not in it, nor the names for `to`.

## How they travel

wasvy has no events for mods. What mods do have is components that they can give to entities, look for, and remove.
That is enough:

1. The mod of the button gives the entity the component `rune:signal/@alice/ui/button/pressed`, with `{}`.
2. At the start of the next frame, the runtime takes it away, and gives `gate` the component
   `rune:action/@bob/castle/door/open`.
3. The mod of the door finds that with a query, opens the door, and removes the component.

```rust
// In the mod of the button, in any system.
commands.entity(&button.entity()).insert(&[(PRESSED.to_owned(), b"{}".to_vec())]);

// In the mod of the door, with a query for Ref(DOOR) and Ref(OPEN).
while let Some(door) = doors.iter() {
    commands.entity(&door.entity()).remove(&[OPEN.to_owned()]);
    // Open it.
}
```

- **The names are those of the mods themselves**, as for [components](placing.md#passing-them-to-the-runtime). A mod
  knows neither the aliases of the project nor the other mod.
- **The value of an action is a list**, with one table for each time: `[{}]`, or `[{ "points": 5 }, { "points": 1 }]`.
  Two coins that are taken in the same frame are two times. A door can ignore how many there are.
- **It stays until the mod removes it**, and what comes in the meantime is added to the list. So it does not matter in
  which schedule a mod looks: in `FixedUpdate`, which runs not at all in some frames and twice in others, it would
  otherwise miss some. A mod that never removes one that it declares has a list that grows.
- **A signal is given at most once in a frame** by an entity, as it can have the component only once.
- **A frame later**, always. Passing them on within the frame would depend on the order in which mods run.
- **Actions of a whole mod** come on an entity of their own, which the runtime makes, as it does for
  [configs](mod-config.md#passing-them-to-the-mod).
- **A signal that the project joins to nothing** stays on the entity, where nobody looks at it. Giving it again
  changes nothing.

The runtime finds the entity for `to` when it spawns the scene, since only then it knows which of ten gates it is. If
it is gone by the time of the signal, nothing happens. Only entities with `on` are looked at in each frame.

In the JSON of [all scenes](placing.md#passing-them-to-the-runtime), an entity has `on` with the full names and, for
`to`, the number of the entity in its scene.

## What was tried

With two mods, a button and a door, in the native runtime without a window. The runtime's part was written by hand in
a program around it:

| | |
|---|---|
| A signal leads to actions on another entity and for a whole mod, one frame later | Yes |
| With a scene that is there twice, each button opens the door of its own | Yes |
| Two buttons for one door in one frame are two times in its list | Yes |
| Values arrive, four times `{ "amount": 5 }` from four buttons | Yes |
| Taking an action in `FixedUpdate` gets each once | Yes |

Not tried: in the browser, and with very many entities.

## Steps

Each is of use without the next.

1. **In mods** (done): `signals` and `actions` of components in `rmod.toml`, checked by `scribe publish` and the registry,
   and shown on its pages.
2. **In scenes**: `on` with `do` and `to`, checked by `rune run` and `rune pack`, in the schema for editors, and
   passed on by the runtime. An example, and the book.
3. **Actions of a whole mod**.
4. **Values**: `schema` of an action, and `with`.

## Not taken

- **`[[connect]]` in `rune.toml`**, with `from` and `to`, as was sketched at first. It joins mods, not entities: which
  button and which door stays open. In a scene it would work, but both would need names, and it would be far from the
  button.
- **`on.mods.ui.button.pressed = { gate = "mods.castle.door.open" }`**: shorter, but one entity could not do two
  things, and there would be no room for `with`.
- **Looking for `to` in the scenes around it too**, up to `main`. What a scene does would depend on where it is
  placed, and mods can show any scene anywhere, so `rune` could not check it.
- **Signals that all mods hear, by a name that the project makes up**: nothing would say who gives and who takes them,
  and a mistyped name could not be told from one that is not used yet.
- **A new interface for mods**, with functions to send and receive. It would be clearer to read, but wasvy's interface
  is not ours, and [what there is](#how-they-travel) does it.
- **Removing actions after one frame**, so that mods do not have to. Those who look in `FixedUpdate` would miss some.
- **Conditions**, such as "only if the key was found". That is programming, and up to a mod: one that takes `try`, and
  gives `opened` or `refused`.

## Open questions

- **Reaching into a scene that is placed**, to open the gate of one of ten camps from outside. `to` could be a list of
  names, `["camp_1", "gate"]`. But then what is outside depends on what is called how inside. Or a scene says itself
  which signals and actions it has, as a mod does.
- **What Rune has to give and take itself**, such as showing another scene, or removing an entity. Each is an action
  that many games need, and a mod could do it too.
- **Mods that depend on each other** can give actions as well, by their names. Whether that should be part of the
  contract is not decided: what they write would replace a list that was not taken yet.
