# The concept: buildless game development

Status: a direction, not a specification. It says what making a game with Rune should be like, what that is called and
why. What a project can do without code today is in [how far it is](#how-far-it-is).

**Buildless game development: compose mods, not builds.**

## In short

1. Whoever makes a **mod** writes code and builds it, once, for every game that uses it.
2. Whoever makes a **game** chooses mods, configures them, places what they define and adds assets. The game has no
   build.
3. A game has code of its own only where a mod asks for some.

| | Makes | Writes | Builds |
|---|---|---|---|
| Author of a mod | An [rmod](../spec/rmod.md) | Code, and the schemas of what others can fill in | The mod |
| Author of a game | An [rpak](../spec/rpak.md) | `rune.toml`, configs, scenes | Nothing |

One person can be both. A game may have mods of its own in its directory, by `path`. Writing one is making a mod, with
its code and its build, and the game around it still has none.

`rune pack` is not a build in this sense: it puts files that are there into one, and compiles nothing.

## What buildless means

As with "serverless", the thing has not gone away: it is someone else's. There are servers behind a serverless
application, and there are builds behind a buildless game. Its author does not have to run or know about them.

It says nothing about code. A game with a few lines that a mod asked for is as buildless as one without any.

### Prebuilt and buildless

Mods are prebuilt, so games are buildless. The first is about a file, the second about how one works, and the first
alone is not enough:

| | Who builds | What is left for whoever uses it |
|---|---|---|
| A prebuilt tool, as from `cargo binstall` | The author of the tool | To run it. Nothing new is made of it |
| A prebuilt library | The author of the library | To build their own program with it |
| An rmod | The author of the mod | To compose it with others into a game, without a build |

No build is left because mods are WebAssembly components, which the runtime loads when the game starts. Nothing links
them into a program first. To run them, the runtime compiles them for the machine, or [in browsers](web.md) to
JavaScript. That happens by itself where the game is played, and is no step of making one.

The closest relative is Docker Compose with images that others built: `rune.toml` is like `compose.yaml`, and mods are
like the images.

### Games in HTML, CSS and JavaScript

A game written in plain HTML, CSS and JavaScript has no build either, and "buildless" is what web developers call
working without a bundler. So having no build does not set Rune apart. Why there is none, and what the author does
instead, do:

| | Plain HTML, CSS and JavaScript | Rune |
|---|---|---|
| Why there is no build | Browsers run the source as it is | The authors of the mods have done it |
| The author of a game | Writes code | Chooses mods, configures and places them |
| Parts are joined by | Code, which differs for each library | Config, by a contract that is the same for all mods |
| A mistake in that is found | Mostly by running the game | By `rune`, before anything runs |

The web is ahead in two things. What no library does can be written on the spot, where a game in Rune needs a new mod,
and so a build of it. And a browser and a text editor are enough to start.

Parts with such a contract could be made for JavaScript too. What Rune has is that the contract is there from the start,
for every mod. This is why "buildless" should not stand without "compose mods, not builds": the second half is what
sets Rune apart.

## Declared, not programmed

A game is declared, not programmed: it says which mods it has, how they are set up and what is placed where. The mods do
the rest.

| Written in | Says | Carried out by |
|---|---|---|
| `rune.toml` | Which mods, in which versions | `rune`, which picks and downloads them |
| `config/<alias>.toml` | The values a mod works with | The mod, once `rune` has checked them |
| `scenes/<name>.toml`, [not there yet](placing.md) | What is there, and where | The runtime, which spawns it, and the mods, which move it |

This is apart from being buildless. A game in plain JavaScript is buildless, and mostly programmed. Being declared has limits:

- **Only putting a game together is declarative.** How an enemy finds its way is code like any other, inside a mod.
- **What is declared is the start.** Kubernetes and React keep bringing what is there in line with what was declared. A
  scene only says what is there at first, and mods change it from then on.
- **Code that a mod asks for** may not be declarative, and then that part of the game is not.

## What follows for the design

- **What a game needs from a mod has to be in the mod's contract.** A value that is only in the mod's code can only be
  changed with a build. This is why mods [say what they expose](mod-config.md).
- **Mistakes have to be found without a compiler.** `rune` checks what a project fills in against the schemas of its
  mods, before anything runs.
- **What a game writes stays declarative where it can.** This is for what is not designed yet too: connecting what is
  placed should first be tried as something to declare, before it takes code.
- **A build that the author of a game has to run is a last resort.** Where a feature seems to need one, it should first be
  tried as a mod, or as a part of the runtime.

## How far it is

| A game can | |
|---|---|
| Choose mods, from a registry or a directory | Yes |
| [Configure them and give them assets](mod-config.md) | Yes |
| [Place what they define](placing.md) in scenes | Designed. Mods can name their components, projects cannot place them yet |
| [Connect](placing.md#connecting) what is placed | Not designed |
| Have code that a mod asks for | Not designed |

Until the last three are there, many games need a mod of their own, and so a build of that mod.

## The name Rune

"Rune" can be read as an acronym, in two ways:

- **Runtime Uniting Nimble Extensions**: the formal one. The extensions are mods, and the runtime is what brings them
  together into a game.
- **Rune Unites, Never rEbuilds**: the playful one, which contains itself as that of GNU does. It is "compose mods, not
  builds" once more.

The name is still written "Rune", not "RUNE".

## Names not taken

- **Mod-first**: can be read as "write a mod first", which is about the other author.
- **Mod-native**: sounds like mods in native code, and they are WebAssembly.
- **Composable**: true, but said of much else, and it leaves out that there is no build.
- **No-code**: wrong, as a mod may ask for code.
- **Low-code**: makes one think of a visual editor, which is not what this is about.
- **Runecrafting**: says nothing to those who do not know Rune, and is the name of a skill in RuneScape.

"Buildless" has a weakness too: it says what is missing, not what one does instead. So it goes with "compose mods, not
builds" wherever it is introduced.

## Open questions

- **What code that a mod asks for looks like.** It must not need a build, or the game is no longer buildless. A script
  that the mod interprets would do, and could come as an asset.
- **Whether apps are named apart.** Rune is for interactive apps too, and all of this holds for them, but the name says
  "game".
