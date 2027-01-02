//! Release tasks, run as `cargo xtask <task>`: packaging runtimes into toolchain archives
//! and publishing the signed index a front installs them from (see
//! `docs/design/toolchains.md`).
//!
//! They use `rune_toolchain`, the code a front installs with, so what is published is what a
//! front reads.
//!
//! Apart from these, `cargo xtask setup` prepares a fresh clone, `install-tsc` is the part of
//! it that CI needs, `pre-commit`, `commit-msg` and `pre-push` check commits and branch names,
//! for the hooks in `.githooks`, and `pr-message`, `language` and `check-versions` check pull
//! requests, what is written and the versions of crates, for CI.
//!
//! `build-mod` builds the mods in `examples`, and `html-engine` what shows web exports of other
//! engines.
//!
//! `web`, with the feature of that name, builds and tests what runs Rune in browsers.

pub mod build_mod;
pub mod commit_msg;
pub mod html_engine;
pub mod index;
pub mod language;
pub mod package;
pub mod pre_commit;
pub mod pre_push;
pub mod setup;
pub mod tsc;
pub mod versions;
#[cfg(feature = "web")]
pub mod web;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
