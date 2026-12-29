//! Builds the mod in `bench` and an rpak with it.

use crate::{Result, output, repository, web};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// The path of an rpak with the mod that has `feature`.
pub fn pack(feature: &str) -> Result<PathBuf> {
    let bench = web().join("bench");
    output(
        Command::new(env!("CARGO"))
            .args(["build", "--quiet", "--locked", "--release"])
            .args(["--target", "wasm32-wasip2", "--features", feature])
            .arg("--manifest-path")
            .arg(bench.join("Cargo.toml")),
    )?;
    let project = bench.join("target/projects").join(feature);
    let module = project.join("mods/bench");
    if project.exists() {
        fs::remove_dir_all(&project)?;
    }
    fs::create_dir_all(&module)?;
    fs::copy(
        bench.join("target/wasm32-wasip2/release/bench.wasm"),
        module.join("bench.wasm"),
    )?;
    fs::write(
        module.join("rmod.toml"),
        "[mod]\nname = \"bench\"\nversion = \"0.1.0\"\ndescription = \"Measured\"\n\
         entry = \"bench.wasm\"\n",
    )?;
    fs::write(
        project.join("rune.toml"),
        format!(
            "[project]\nname = \"{feature}\"\nversion = \"0.1.0\"\nrune = \">=0.0.1\"\n\n\
             [mods]\nbench = {{ path = \"mods/bench\" }}\n"
        ),
    )?;
    let rpak = project.with_extension("rpak");
    output(
        Command::new(env!("CARGO"))
            .args(["run", "--quiet", "--manifest-path"])
            .arg(repository().join("Cargo.toml"))
            .args(["-p", "runeengine_cli", "--", "pack", "--offline"])
            .arg(&project)
            .arg("--output")
            .arg(&rpak),
    )?;
    Ok(rpak)
}
