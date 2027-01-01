//! Builds the mod in `mods/bench` and an rpak with it.

use super::{Result, bench_mod, output, repository};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// The path of an rpak with the mod that has `feature`, and the assets that it loads.
pub fn pack(feature: &str) -> Result<PathBuf> {
    let bench = bench_mod();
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
            "[project]\nname = \"{feature}\"\nversion = \"0.1.0\"\n\n[compat]\nrune = \">=0.0.1\"\n\n\
             [mods]\nbench = {{ path = \"mods/bench\" }}\n"
        ),
    )?;
    let assets = project.join("assets");
    fs::create_dir_all(assets.join("data"))?;
    fs::write(assets.join("data/hello.txt"), "Hello from a file")?;
    fs::copy(
        repository().join("examples/projects/hello_web/assets/mark.png"),
        assets.join("mark.png"),
    )?;
    let rpak = project.with_extension("rpak");
    output(
        Command::new(env!("CARGO"))
            .args(["run", "--quiet", "--locked", "-p", "runeengine_cli", "--"])
            .args(["pack", "--offline"])
            .arg(&project)
            .arg("--output")
            .arg(&rpak)
            .current_dir(repository()),
    )?;
    Ok(rpak)
}
