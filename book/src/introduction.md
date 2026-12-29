# Introduction

Rune is a moddable engine for games and interactive apps, built on [Bevy](https://bevy.org)
with WebAssembly mods.

A Rune project is a directory with a `rune.toml`, which names the mods it is made of. Mods are
WebAssembly components, so they can be shared, versioned and combined without rebuilding the
engine. The `rune` command downloads the mods a project needs, picks a runtime it works with,
and starts it.

> **Early development.** Rune is at 0.0.x: anything can change from one version to the next.
> This book follows the `main` branch, which can be ahead of the latest release.

Start by [installing Rune](installing.md), then [start a project](starting-a-project.md) or
[run one](running-a-project.md).
