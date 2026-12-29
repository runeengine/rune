//! `rune-web-server export`.

use crate::browser::Browser;
use crate::site::Site;
use crate::test::{is_compressed, runs};
use crate::{Result, fails_with, output, repository, same, www};
use std::fs;
use std::path::Path;
use std::process::Command;

/// Exports the page to `site`.
pub fn export(site: &Path, rpak: Option<&Path>) -> Result<()> {
    let mut command = Command::new(repository().join("target/debug/web/rune-web-server"));
    command.arg("export").arg(site);
    if let Some(rpak) = rpak {
        command.arg("--rpak").arg(rpak);
    }
    output(&mut command)?;
    Ok(())
}

/// Exports the page with the demo, and runs that as a site would serve it.
pub async fn works(browser: &Browser) -> Result<()> {
    let rpak = www().join("hello_web.rpak");
    let dir = tempfile::Builder::new().prefix("rune-export-").tempdir()?;
    let site = dir.path().join("site");
    export(&site, Some(&rpak))?;
    // Again, into what is there. What was compressed of files that change is out of date.
    let changed = ["index.html", "project.rpak", "pkg/build.js"];
    let compressed = |name: &str| site.join(format!("{name}.br"));
    for name in changed.into_iter().chain(["other"]) {
        fs::write(compressed(name), "old")?;
    }
    export(&site, Some(&rpak))?;
    let left: Vec<_> = changed
        .into_iter()
        .filter(|name| compressed(name).exists())
        .collect();
    let expected = if is_compressed()? {
        vec!["pkg/build.js"]
    } else {
        vec![]
    };
    same("compressed files left", &left, &expected)?;
    same("others left", &compressed("other").exists(), &true)?;
    let served = Site::serve(&site, 0)?;
    runs(browser, &served.url).await?.0.close().await?;

    let other = dir.path().join("other");
    fs::write(&other, "")?;
    fails_with(export(dir.path(), None), "has other files in it")?;
    let new = dir.path().join("new");
    fails_with(export(&new, Some(&other)), "invalid rpak")?;
    same("a failed export left something", &new.exists(), &false)
}
