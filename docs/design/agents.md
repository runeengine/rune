# Rune for coding agents

Status: a direction, decided; none of [the steps](#steps) is implemented. Each can be started on its own. What is said
here of `rune` today is from reading its code, in January 2027.

How Rune can be made easy to use for coding agents, such as Claude Code and Codex: programs that make and change a
project for someone, by editing its files and running commands.

## In short

1. **Tell them**: a skill says how a mod and a project are made.
2. **Answer them**: commands that show something can print it as JSON, and so can what fails.
3. **Let them check**: `rune check` finds what is wrong with a project without starting it.

People come first. What people see by default stays made for them, and whatever is made for agents should be of use to
scripts, CI and editors too.

## Why

Much of Rune suits agents as it is. A project is [text that nothing has to build](concept.md), and its configs and scenes
have schemas. What is missing:

- **They do not know Rune.** It is new, and [changes without staying compatible](toolchains.md#until-the-runtime-is-100).
  What a model learned of it, if anything, is likely outdated, and it may write for Bevy what does not hold for mods.
- **They have to read prose.** `rune toolchain list`, `rune rpak list` and the others print lines for people, whose wording
  can change at any time. Every failure of the command itself exits with 1, and what to do about it is a sentence.
- **They cannot check without running.** Agents work in a loop: change, check, change again. `rune run` checks a project,
  but then opens a window and goes on until someone closes it. `rune pack` checks too, but writes an rpak.

## Skills

A skill is a directory with a `SKILL.md`: instructions that an agent reads when a task needs them. Several agents read the
same format.

- **The first is for making a mod**: start it, name it in `rune.toml`, build it, run it, and read what went wrong.
- **Short, with links**: it says in which order to do things and what agents get wrong. How things are is in
  [the book](../../book/src/writing-a-mod.md) and [the specifications](../spec/rmod.md), which it links to. A copy would be
  outdated soon.
- **Changed with what it describes**: a pull request that makes a skill wrong corrects it, as with specifications.
- **Tried, not only read**: a skill is good if an agent that has nothing else makes a mod that runs.

## Output for programs

- **Only when asked for**, with `--format json`. Without it, commands print what they do now.
- **An option with a value, not `--json`**: other formats can be added as values, without an option for each that excludes
  the others. [TOON](https://github.com/toon-format/toon), which says what JSON does in fewer tokens, may become
  `--format toon`.
- **The same data in every format**: commands make one value, and the format is only how it is written. So a format is
  added in one place, for all commands at once.
- **First for what only shows something**: `rune toolchain list`, `rune rpak list`, `rune rpak inspect`,
  `rune config show`, `rune scribe store list` and `rune scribe search`. Commands that change something follow if there is
  a use for it.
- **One value on stdout**, and nothing else. Progress, warnings and notes go to stderr.
- **Nothing found is an empty list**, not a sentence, and not a failure.
- **No promise yet**: as everything else, its form can change until the runtime is 1.0.0, and changelogs say so.

### Failures

With `--format json`, a command that fails prints this on stdout instead, and exits with something other than 0:

```json
{
  "error": {
    "code": "no-toolchain",
    "message": "no installed toolchain matches 0.3",
    "hint": "rune toolchain install 0.3"
  }
}
```

- `code` is for programs: it stays the same when the message is worded better.
- `message` is what people are told.
- `hint` is what to do about it, and is left out where nobody can say.

Errors are strings in much of `rune_cli`, so they need types first. That makes it a step of its own.

### stdout for people

`rune run` prints `Running: ...` on stdout, where what the project prints goes too. That line belongs on stderr, whoever
reads it.

## Checking a project

`rune check` does what `rune run` does up to starting the runtime, and stops there: it reads `rune.toml`, builds and resolves
the mods, and checks configs, scenes and what mods require of the runtime.

- **All it finds, not the first**: whoever corrects one mistake at a time has to run it for each. Configs and scenes
  each tell all that is wrong in them already, but scenes are only read once the configs are right.
- **The same code as `rune run`**: what passes one must not fail the other. It is that code with an end, not a second
  check beside it.
- **Where it is wrong**: the file, and the place in it, as far as they are known. With `--format json`, as a list.
- **What it cannot find** is what only running shows, such as a mod that panics. An end for `rune run`, after some time or
  frames, would help there, and is not designed yet.

It is as useful in CI, and to people without an agent.

## What is not planned

- **A server for MCP**: agents that can edit a project can run commands. A server would be a second interface to keep up
  with the first. It can be thought about again for what commands cannot do, such as looking into a running game.
- **JSON by default**, as some tools for agents have it: `rune` is used by people directly.
- **Commands for agents alone**: see [above](#in-short).

## Steps

None needs another, but for the third, which builds on the second.

1. **A skill** for making a mod. It changes no code, and likely helps most, so it comes first.
2. **`--format json`** for commands that show something, and `Running: ...` on stderr.
3. **Failures in that format** too, with types for errors.
4. **`rune check`**, first for people, and with `--format` once that is there.

## Open questions

- **Whether TOON is worth it**: whether agents read it as well as JSON, and how many tokens it saves on what `rune`
  prints, is to be measured first.
- **Where skills are kept**: in this repository, they describe what is on `main`, while whoever uses them has a released
  `rune`. If `rune` brings them and writes them into a project, they fit its version, but are only corrected by a release.
- **Whether `rune new` adds something for agents**, such as an `AGENTS.md`, or only when asked to.
- **Codes of errors**: whether exit codes should tell some failures apart too, for scripts that read no JSON.
