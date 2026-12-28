//! Packs a project directory into an rpak, with its mods resolved as `rune run` does.
//!
//! ```sh
//! cargo run -p runeengine_rpak --example pack -- <PROJECT DIR> <OUT.rpak>
//! ```

use rpak::Package;
use std::error::Error;
use std::path::Path;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [project, out] = args.as_slice() else {
        return Err("usage: pack <PROJECT DIR> <OUT.rpak>".into());
    };
    let project = Path::new(project);

    let store = scribe::RuneHome::from_env()?.mod_store();
    let mods = scribe::resolve_project(project, &store)?
        .into_iter()
        .map(|module| rmod::Package::from_mod_dir(module.dir))
        .collect::<Result<Vec<_>, _>>()?;
    let archive = Package::from_project_dir(project, mods)?.to_archive();
    std::fs::write(out, &archive)?;
    println!("{out}: {} bytes", archive.len());
    Ok(())
}
