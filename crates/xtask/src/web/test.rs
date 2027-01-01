//! Runs rpaks in the page, and checks what they do.

use super::browser::{Browser, Page};
use super::pack::pack;
use super::site::Site;
use super::{Result, command_line, demo, export, same, www};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use regex::Regex;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;
use tokio::time::sleep;

/// What the page says of a project it started.
#[derive(Debug, Deserialize)]
pub struct Prepared {
    pub seconds: String,
    pub cached: Cached,
    /// The path of each, and its text if it is one.
    pub assets: Vec<(String, String)>,
}

/// What was there from an earlier run: the files of the rpak, and how many compiled mods.
#[derive(Debug, Deserialize, PartialEq)]
pub struct Cached {
    pub files: bool,
    pub mods: u32,
}

/// The `text` that the scene of the demo gives the component of its mod.
pub const DEMO_TEXT: &str = "Hello from a scene";

/// How many of those one `mark.png` has.
const ONE_MARK: u32 = 4864;

const PREPARED: &str = "(async () => {
    const { cached, seconds, assets } = window.prepared;
    const text = async (path, file) => path.endsWith('.txt') ? await file.text() : '';
    const texts = assets.map(async ([path, file]) => [path, await text(path, file)]);
    return { cached, seconds, assets: await Promise.all(texts) };
})()";

/// How many pixels of a picture, a PNG, are of the color of the demo's `mark.png`.
const MARK_PIXELS: &str = "async (png) => {
    const picture = await createImageBitmap(new Blob([new Uint8Array(png)]));
    const context = new OffscreenCanvas(picture.width, picture.height).getContext('2d');
    context.drawImage(picture, 0, 0);
    const { data } = context.getImageData(0, 0, picture.width, picture.height);
    const is = (i, color) => Math.abs(data[i] - color) < 12;
    let count = 0;
    for (let i = 0; i < data.length; i += 4) {
        if (is(i, 232) && is(i + 1, 96) && is(i + 2, 48)) count += 1;
    }
    return count;
}";

pub async fn run(screenshot: Option<&Path>) -> Result<()> {
    let interface = pack("interface")?;
    let image = pack("image")?;
    let std = fs::read(pack("std")?)?;
    let site = Site::serve(&www(), 0)?;
    let browser = Browser::launch(800, 600).await?;
    println!("{}", browser.version().await?);
    // The browser is closed whether or not this fails.
    let result = test(&browser, &site, &interface, &image, &std, screenshot).await;
    browser.close().await?;
    result
}

async fn test(
    browser: &Browser,
    site: &Site,
    interface: &Path,
    image: &Path,
    std: &[u8],
    screenshot: Option<&Path>,
) -> Result<()> {
    demo_works(browser, site, screenshot).await?;
    if is_compressed()? {
        compressed_files_match(browser, site).await?;
        println!("compressed files: match");
    }
    interface_works(browser, site, interface).await?;
    image_loads(browser, site, image).await?;
    println!("interface: works");
    std_works(browser, site, std).await?;
    unknown_import_fails(browser, site, std).await?;
    println!("std: works");
    command_line::works(browser, &built("rune")?).await?;
    println!("rune run --web: works");
    export::works(browser).await?;
    println!("export: works");
    bad_rpaks_fail(browser, site).await?;
    println!("bad rpaks: refused");
    Ok(())
}

async fn demo_works(browser: &Browser, site: &Site, screenshot: Option<&Path>) -> Result<()> {
    let url = format!("{}?rpak=hello_web.rpak", site.url);
    let cached = |files, mods| Cached { files, mods };
    let (page, first) = runs(browser, &url).await?;
    // What the scene joins.
    page.wait_for_log("A text turns the other way").await?;
    same(
        "kept before the first run",
        &first.cached,
        &cached(false, 0),
    )?;
    println!("first run: ready in {} s", first.seconds);
    if let Some(path) = screenshot {
        fs::write(path, page.screenshot(600).await?)?;
    }
    page.close().await?;

    let runtime = format!("/pkg/{}/runtime_bg.wasm", built("runtime")?);
    let asked = site.take_asked();
    if !asked.contains(&runtime) {
        return Err(format!("the first run did not ask for {runtime}: {asked:?}").into());
    }
    let (page, second) = runs(browser, &url).await?;
    let mut asked = site.take_asked();
    asked.retain(|path| path.starts_with("/pkg/"));
    if !is_compressed()? {
        // So large that it depends on the space there is whether the browser keeps it.
        asked.retain(|path| *path != runtime);
    }
    // Of the build, only which one it is.
    same("asked for again", &asked, &vec!["/pkg/build.js".to_owned()])?;
    same(
        "kept before the second run",
        &second.cached,
        &cached(true, 1),
    )?;
    println!("second run: ready in {} s, from OPFS", second.seconds);
    page.close().await
}

/// Opens the demo, and checks that its mod runs, draws and has its assets.
pub async fn runs<'a>(browser: &'a Browser, url: &str) -> Result<(Page<'a>, Prepared)> {
    runs_with(browser, url, &demo_note()?, DEMO_TEXT).await
}

/// As [`runs`], with another text in the demo's `note.txt`, and `text` in its scene.
pub async fn runs_with<'a>(
    browser: &'a Browser,
    url: &str,
    note: &str,
    text: &str,
) -> Result<(Page<'a>, Prepared)> {
    let page = browser.open(url).await?;
    let hello = format!("Hello from spinner! It shows: {text}");
    page.wait_for_log(&hello).await?;
    // The mod turns its text, so the picture has to keep changing.
    let mut before = page.screenshot(500).await?;
    let mut changes = 0;
    page.wait_for("the picture to move", async || {
        let after = page.screenshot(500).await?;
        changes = if after == before { 0 } else { changes + 1 };
        before = after;
        Ok(changes >= 3)
    })
    .await?;
    // Twice: the mod shows the one that its config names, which it only has the path of, and the scene has one.
    page.wait_for("the image", async || {
        let shown = page.screenshot(500).await?;
        let pixels: u32 = page
            .evaluate(&format!("({MARK_PIXELS})({shown:?})"))
            .await?;
        Ok(pixels > ONE_MARK * 3 / 2)
    })
    .await?;
    page.has_no_errors()?;
    // Comes after the mod, when the page gets to it.
    page.wait_until_ready().await?;
    let prepared: Prepared = page.evaluate(PREPARED).await?;
    let assets = [("mark.png", ""), ("note.txt", note)];
    let assets = assets
        .map(|(path, text)| (path.to_owned(), text.to_owned()))
        .to_vec();
    same("the assets", &prepared.assets, &assets)?;
    Ok((page, prepared))
}

pub fn demo_note() -> Result<String> {
    Ok(fs::read_to_string(demo().join("assets/note.txt"))?)
}

/// Compares what the browser gets, compressed, with the files: those of `bundle --dist`.
async fn compressed_files_match(browser: &Browser, site: &Site) -> Result<()> {
    let (runtime, compiler, rpak) = (built("runtime")?, built("compiler")?, built("rpak")?);
    let page = browser.open(&site.url).await?;
    for name in [
        format!("{runtime}/runtime_bg.wasm"),
        format!("{runtime}/runtime.js"),
        format!("{compiler}/compiler_bg.wasm"),
        format!("{rpak}/rpak_bg.wasm"),
    ] {
        let hash = Sha256::digest(fs::read(www().join("pkg").join(&name))?);
        let got: (Option<String>, Vec<u8>) = page
            .evaluate(&format!(
                "(async () => {{
                    const response = await fetch('pkg/{name}');
                    const hash = await crypto.subtle.digest('SHA-256', await response.arrayBuffer());
                    const encoding = response.headers.get('content-encoding');
                    return [encoding, Array.from(new Uint8Array(hash))];
                }})()"
            ))
            .await?;
        same(&name, &got, &(Some("br".into()), hash.to_vec()))?;
    }
    page.close().await
}

/// Runs a mod that uses most of the interface, and says what it finds.
async fn interface_works(browser: &Browser, site: &Site, rpak: &Path) -> Result<()> {
    let page = browser.open(&site.url).await?;
    page.choose("input", rpak).await?;
    page.wait_for_log("interface: removed").await?;
    // It would find more in the next frames if something was not removed.
    sleep(Duration::from_millis(500)).await;
    let said = page.logged(&Regex::new(r"interface: \w+( \d+)?")?);
    let expected = [
        "interface: changed",
        "interface: found 2",
        "interface: hit 1",
        "interface: hit 2",
        "interface: hurt 2",
        "interface: counted 3",
        "interface: removed",
    ];
    same("it said", &said, &expected.map(String::from).to_vec())?;
    page.has_no_errors()?;
    page.close().await
}

/// Runs a mod that loads an image by itself.
async fn image_loads(browser: &Browser, site: &Site, rpak: &Path) -> Result<()> {
    let page = browser.open(&site.url).await?;
    page.choose("input", rpak).await?;
    page.wait_for_log("image: loaded").await?;
    let said = page.logged(&Regex::new("image: [a-z]+")?);
    let expected = ["image: loading", "image: loaded"];
    same("it said", &said, &expected.map(String::from).to_vec())?;
    page.has_no_errors()?;
    page.close().await
}

/// Runs a mod that uses what the standard library needs WASI for.
async fn std_works(browser: &Browser, site: &Site, rpak: &[u8]) -> Result<()> {
    let page = browser.open(&site.url).await?;
    page.choose_contents("input", rpak).await?;
    // Written without the end of a line, just before it exits.
    page.wait_for_log("std: exits").await?;
    page.wait_for_log("system `bench::spawn` failed").await?;
    let expected = [
        "std: in parts, \u{3042}",
        "std: to stderr",
        "std: args 0",
        "std: vars 0",
        "std: stdin Some(0)",
        "std: terminal false",
        "std: after 2026 true",
        "std: slept true",
        "std: map 2",
        "std: read true",
        "std: write true",
        "std: list true",
        "std: tcp true",
        "std: udp true",
        "std: lookup true",
        "std: exits",
    ];
    let said = page.logged(&Regex::new("std: .*")?);
    same("it said", &said, &expected.map(String::from).to_vec())?;
    page.close().await
}

/// Runs a mod that imports what there is not.
async fn unknown_import_fails(browser: &Browser, site: &Site, rpak: &[u8]) -> Result<()> {
    let (from, to) = ("wasi:random/insecure-seed", "wasi:random/insecure-xxxx");
    let mut tar = unpacked(rpak)?;
    let mut start = 0;
    while let Some(at) = find(&tar, from, start) {
        start = at + from.len();
        tar[at..start].copy_from_slice(to.as_bytes());
    }
    same("it imports nothing to rename", &(start == 0), &false)?;
    let page = browser.open(&site.url).await?;
    page.choose_contents("input", &packed(&tar)?).await?;
    page.wait_for_log(&format!("mods cannot import {to} here"))
        .await?;
    page.close().await
}

async fn bad_rpaks_fail(browser: &Browser, site: &Site) -> Result<()> {
    let rpak = fs::read(www().join("hello_web.rpak"))?;
    let (old, new) = (br#"rune = ">=0.0.1""#, br#"rune = ">=9.0.1""#);
    // Only what the compiler here made may reach the runtime, never compiled code from an rpak.
    let compiled = edited(&rpak, "mods/spinner/spinner.wasm", b"\0asm", b"\x7fELF")?;
    for (rpak, expected) in [
        (b"not an rpak".to_vec(), "invalid rpak archive"),
        (
            edited(&rpak, "rpak.toml", old, new)?,
            r"needs Rune `>=9\.0\.1`, but this runtime is \d",
        ),
        (compiled, "mod `spinner` cannot be compiled"),
    ] {
        let page = browser.open(&site.url).await?;
        page.choose_contents("input", &rpak).await?;
        says_error(&page, expected).await?;
        page.close().await?;
    }
    Ok(())
}

/// Opens a page that cannot start, and checks that it says so with `expected`, a pattern.
pub async fn open_message(browser: &Browser, url: &str, expected: &str) -> Result<()> {
    let page = browser.open(url).await?;
    says_error(&page, expected).await?;
    page.close().await
}

async fn says_error(page: &Page<'_>, expected: &str) -> Result<()> {
    let mut message = String::new();
    page.wait_for("an error", async || {
        message = page
            .evaluate("document.querySelector('#message').textContent")
            .await?;
        Ok(message.starts_with("error"))
    })
    .await?;
    if Regex::new(expected)?.is_match(&message) {
        Ok(())
    } else {
        Err(format!("expected `{expected}`, not `{message}`").into())
    }
}

/// What `build.js` has for `key`: the directories in `pkg`, and the version of Rune.
fn built(key: &str) -> Result<String> {
    let build = fs::read_to_string(www().join("pkg/build.js"))?;
    let value = Regex::new(&format!("(?m)^  {key}: \"(.*)\",$"))?;
    let found = value.captures(&build);
    Ok(found.ok_or_else(|| format!("build.js has no {key}"))?[1].to_owned())
}

/// Whether it was built with `--dist`.
pub fn is_compressed() -> Result<bool> {
    let runtime = www().join("pkg").join(built("runtime")?);
    Ok(runtime.join("runtime_bg.wasm.br").is_file())
}

/// `rpak` with `from` replaced by `to`, of the same length, in the file at `path`.
fn edited(rpak: &[u8], path: &str, from: &[u8], to: &[u8]) -> Result<Vec<u8>> {
    let mut tar = unpacked(rpak)?;
    let start = find(&tar, path, 0).ok_or_else(|| format!("no {path}"))?;
    let at = find(&tar, from, start).ok_or_else(|| format!("nothing to replace in {path}"))?;
    tar[at..at + from.len()].copy_from_slice(to);
    packed(&tar)
}

/// Where `what` is in `data`, from `start` on.
fn find(data: &[u8], what: impl AsRef<[u8]>, start: usize) -> Option<usize> {
    let what = what.as_ref();
    let found = data[start..].windows(what.len()).position(|w| w == what);
    found.map(|at| start + at)
}

fn unpacked(rpak: &[u8]) -> Result<Vec<u8>> {
    let mut tar = Vec::new();
    GzDecoder::new(rpak).read_to_end(&mut tar)?;
    Ok(tar)
}

fn packed(tar: &[u8]) -> Result<Vec<u8>> {
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(tar)?;
    Ok(gzip.finish()?)
}
