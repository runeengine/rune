//! Measures mods. The time is that of the systems of mods, not of the frame.

use super::browser::Browser;
use super::pack::pack;
use super::site::Site;
use super::{Result, www};
use std::path::Path;
use std::time::Duration;
use tokio::time::sleep;

const MEASURE: &str = "(async () => {
    const { runtime } = window.prepared;
    runtime.mod_time();
    await new Promise((resolve) => setTimeout(resolve, 4000));
    return Array.from(runtime.mod_time());
})()";

pub async fn run() -> Result<()> {
    let mut rpaks = Vec::new();
    for feature in ["idle", "entities", "compute"] {
        rpaks.push((feature, pack(feature)?));
    }
    let site = Site::serve(&www(), 0)?;
    for (feature, rpak) in rpaks {
        // One for each, so that nothing of another is still running.
        let browser = Browser::launch(320, 240).await?;
        let result = measure(&browser, &site, &rpak).await;
        browser.close().await?;
        let (frames, ms) = result?;
        println!(
            "{feature:<10}{:.2} ms a frame, {frames} frames",
            ms / frames
        );
    }
    Ok(())
}

/// How many frames there were, and the milliseconds mods took in them.
async fn measure(browser: &Browser, site: &Site, rpak: &Path) -> Result<(f64, f64)> {
    let page = browser.open(&site.url).await?;
    page.choose("input", rpak).await?;
    page.wait_for_log("Hello from bench!").await?;
    page.wait_until_ready().await?;
    // The first frames are not measured: the engine still optimizes the mod.
    sleep(Duration::from_secs(2)).await;
    let time = page.evaluate(MEASURE).await?;
    page.has_no_errors()?;
    Ok(time)
}
