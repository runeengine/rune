//! Packs a project directory into an rpak, with its mods resolved as `rune run` does.
//!
//! ```sh
//! cargo run -p runeengine_rpak --example pack -- <PROJECT DIR> <OUT.rpak>
//! ```

use rpak::{ASSETS_DIR, Package};
use std::collections::BTreeMap;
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
    let lock_path = project.join(rune_manifest::LOCK_FILE_NAME);
    let lock = lock_path
        .exists()
        .then(|| std::fs::read_to_string(lock_path))
        .transpose()?;
    let mut assets = BTreeMap::new();
    let assets_dir = project.join(ASSETS_DIR);
    if assets_dir.is_dir() {
        read_assets(&assets_dir, "", &mut assets)?;
    }

    let manifest = std::fs::read_to_string(project.join(rune_manifest::MANIFEST_FILE_NAME))?;
    let archive = Package::new(manifest, lock, mods, assets)?.to_archive();
    std::fs::write(out, &archive)?;
    println!("{out}: {} bytes", archive.len());
    Ok(())
}

fn read_assets(
    dir: &Path,
    prefix: &str,
    assets: &mut BTreeMap<String, Vec<u8>>,
) -> Result<(), Box<dyn Error>> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| format!("{} is not UTF-8", name.display()))?;
        if entry.path().is_dir() {
            read_assets(&entry.path(), &format!("{prefix}{name}/"), assets)?;
        } else {
            assets.insert(format!("{prefix}{name}"), std::fs::read(entry.path())?);
        }
    }
    Ok(())
}
