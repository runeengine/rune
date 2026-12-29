//! Checks types with the compiler of TypeScript.

use super::bundle::TYPES;
use super::export::export;
use super::{Result, fails_with, output, repository};
use std::fs;
use std::path::Path;
use std::process::Command;

/// What `bundle` makes JavaScript of, each with a tsconfig.json.
const PROJECTS: [&str; 3] = [
    "crates/rpak_web",
    "crates/rune_web_server",
    "crates/wasvy_jco",
];

const PAGE: &str = r##"import { run, type Prepared } from "./rune-web.js";
const ran = await run("a.rpak", { canvas: "#game" });
const prepared: Prepared = ran;
const [file]: File[] = prepared.assets.map(([, file]) => file);
const time: Float64Array = ran.runtime.mod_time();
export { file, time };
"##;

/// As strict as a site may be. Node.js's way of finding modules is the strictest.
const TSCONFIG: &str = r#"{
  "compilerOptions": {
    "target": "esnext",
    "module": "nodenext",
    "strict": true,
    "noEmit": true,
    "types": []
  },
  "files": ["page.ts"]
}
"#;

pub fn run() -> Result<()> {
    if !repository().join(TYPES).is_dir() {
        return Err("the prototype is not built: run `cargo xtask-web bundle`".into());
    }
    output(tsc().arg("--version"))
        .map_err(|e| format!("{e}\nto install tsc, run `cargo xtask install-tsc`"))?;
    for project in PROJECTS {
        check(&repository().join(project))?;
        println!("{project}: fits");
    }
    exported()?;
    println!("exported types: fit");
    Ok(())
}

/// Checks a page in TypeScript that uses the types sites get, and some that misuse them.
fn exported() -> Result<()> {
    let dir = tempfile::Builder::new().prefix("rune-types-").tempdir()?;
    let site = dir.path();
    export(site, None)?;
    fs::write(site.join("package.json"), r#"{ "type": "module" }"#)?;
    fs::write(site.join("tsconfig.json"), TSCONFIG)?;
    let check_page = |page: &str| {
        fs::write(site.join("page.ts"), page)?;
        check(site)
    };
    check_page(PAGE)?;
    // `any` would let these through.
    for (from, to, error) in [
        (r##"canvas: "#game""##, "", "'canvas' is missing"),
        ("mod_time", "no_such", "'no_such' does not exist"),
        (
            "prepared.assets",
            "prepared.no_such",
            "'no_such' does not exist",
        ),
    ] {
        fails_with(check_page(&PAGE.replace(from, to)), error)?;
    }
    Ok(())
}

/// Checks what the tsconfig.json in `dir` names.
fn check(dir: &Path) -> Result<()> {
    let mut tsc = tsc();
    output(tsc.args(["--project", "."]).current_dir(dir))?;
    Ok(())
}

/// The compiler `cargo xtask setup` installs in the clone, or else the one in `PATH`.
fn tsc() -> Command {
    let installed = repository()
        .join(".tools/tsc/lib")
        .join(format!("tsc{}", std::env::consts::EXE_SUFFIX));
    if installed.is_file() {
        Command::new(installed)
    } else if cfg!(windows) {
        // Installed with npm it is a script, which only the shell finds.
        let mut command = Command::new("cmd");
        command.args(["/C", "tsc"]);
        command
    } else {
        Command::new("tsc")
    }
}
