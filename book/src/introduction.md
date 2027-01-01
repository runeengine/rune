# Introduction

Rune is a moddable engine for games and interactive apps, built on [Bevy](https://bevy.org)
with WebAssembly mods.

**Buildless game development: compose mods, not builds.**

Making a game with Rune is choosing mods and putting them together, with no build of the game
itself. Whoever writes a mod builds it, once, for every game that uses it. A game has its own
code only where a mod asks for some.

A Rune project is a directory with a `rune.toml`, which names the mods it is made of. Mods are
WebAssembly components, so they can be shared, versioned and combined without rebuilding the
engine. The `rune` command downloads the mods a project needs, picks a runtime it works with,
and starts it.

> **Early development.** Until the Rune runtime is 1.0.0, backward compatibility is not supported:
> breaking changes go on in all code, documentation and database schemas. Mods made for an older
> runtime may stop working too.
> This book follows the `main` branch, which can be ahead of the latest release.

Start by [installing Rune](installing.md), then [start a project](starting-a-project.md) or
[run one](running-a-project.md).
