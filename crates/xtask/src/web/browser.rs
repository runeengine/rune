//! What the tests need of a browser, over the Chrome DevTools Protocol.

use super::Result;
use chromiumoxide::cdp::browser_protocol::dom::SetFileInputFilesParams;
use chromiumoxide::cdp::browser_protocol::page::{CaptureScreenshotFormat, Viewport as Clip};
use chromiumoxide::cdp::js_protocol::runtime::{
    EventConsoleApiCalled, EventExceptionThrown, RemoteObject,
};
use chromiumoxide::handler::viewport::Viewport;
use chromiumoxide::page::ScreenshotParams;
use chromiumoxide::{BrowserConfig, Page as Tab};
use futures::StreamExt;
use regex::Regex;
use serde::de::DeserializeOwned;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

const TIMEOUT: Duration = Duration::from_secs(30);

pub struct Browser {
    browser: chromiumoxide::Browser,
    events: JoinHandle<()>,
    /// Its profile, and the files chosen in pages. New each time, so nothing is kept from before.
    dir: TempDir,
}

impl Browser {
    pub async fn launch(width: u32, height: u32) -> Result<Self> {
        let dir = tempfile::Builder::new().prefix("rune-e2e-").tempdir()?;
        let mut config = BrowserConfig::builder()
            .new_headless_mode()
            .user_data_dir(dir.path().join("profile"))
            // Off by default, but what is kept is tested here.
            .enable_cache()
            .viewport(Viewport {
                width,
                height,
                ..Default::default()
            })
            // WebGL without a GPU, as in CI.
            .arg("enable-unsafe-swiftshader");
        // Where Ubuntu does not let Chromium make its own sandbox. It only opens the page here.
        if std::env::var_os("CI").is_some() {
            config = config.no_sandbox();
        }
        let (browser, mut handler) = chromiumoxide::Browser::launch(config.build()?).await?;
        // Nothing happens unless this is polled. Errors here are of messages it does not know.
        let events = tokio::spawn(async move { while handler.next().await.is_some() {} });
        Ok(Self {
            browser,
            events,
            dir,
        })
    }

    pub async fn version(&self) -> Result<String> {
        Ok(self.browser.version().await?.product)
    }

    /// Opens a page and records what it logs.
    pub async fn open(&self, url: &str) -> Result<Page<'_>> {
        let tab = self.browser.new_page("about:blank").await?;
        let log = Arc::<Mutex<Vec<String>>>::default();
        let mut messages = tab.event_listener::<EventConsoleApiCalled>().await?;
        let mut errors = tab.event_listener::<EventExceptionThrown>().await?;
        let lines = log.clone();
        // Ends with the page.
        tokio::spawn(async move {
            while let Some(message) = messages.next().await {
                let text: Vec<_> = message.args.iter().map(text).collect();
                lines.lock().unwrap().push(text.join(" "));
            }
        });
        let lines = log.clone();
        tokio::spawn(async move {
            while let Some(error) = errors.next().await {
                let details = &error.exception_details;
                let what = details.exception.as_ref().map(text);
                let what = what.unwrap_or_else(|| details.text.clone());
                lines.lock().unwrap().push(format!("uncaught: {what}"));
            }
        });
        tab.goto(url).await?;
        Ok(Page {
            tab,
            log,
            browser: self,
        })
    }

    pub async fn close(mut self) -> Result<()> {
        self.browser.close().await?;
        self.browser.wait().await?;
        self.events.await?;
        // Some of its processes may take a moment longer, and keep files open on Windows.
        let path = self.dir.keep();
        for _ in 0..50 {
            if std::fs::remove_dir_all(&path).is_ok() {
                return Ok(());
            }
            sleep(Duration::from_millis(100)).await;
        }
        eprintln!("warning: left {}", path.display());
        Ok(())
    }
}

/// A value as the console shows it.
fn text(value: &RemoteObject) -> String {
    match (&value.value, &value.description) {
        (Some(serde_json::Value::String(text)), _) => text.clone(),
        (_, Some(description)) => description.clone(),
        (Some(value), None) => value.to_string(),
        (None, None) => "undefined".into(),
    }
}

pub struct Page<'a> {
    tab: Tab,
    log: Arc<Mutex<Vec<String>>>,
    browser: &'a Browser,
}

impl Page<'_> {
    /// What matches `pattern` in what the page logged, the first in each message.
    pub fn logged(&self, pattern: &Regex) -> Vec<String> {
        let log = self.log.lock().unwrap();
        log.iter()
            .filter_map(|line| Some(pattern.find(line)?.as_str().to_owned()))
            .collect()
    }

    /// Waits until the page has logged something with `text` in it.
    pub async fn wait_for_log(&self, text: &str) -> Result<()> {
        self.wait_for(&format!("`{text}`"), async || {
            Ok(self.log.lock().unwrap().iter().any(|l| l.contains(text)))
        })
        .await
    }

    /// Waits until the page says that it started the rpak.
    pub async fn wait_until_ready(&self) -> Result<()> {
        self.wait_for("the page", async || {
            self.evaluate("window.prepared !== undefined").await
        })
        .await
    }

    pub fn has_no_errors(&self) -> Result<()> {
        let log = self.log.lock().unwrap();
        let bad = |line: &&String| {
            ["uncaught", "panicked", "ERROR"]
                .iter()
                .any(|w| line.contains(w))
        };
        match log.iter().find(bad) {
            Some(line) => Err(line.as_str().into()),
            None => Ok(()),
        }
    }

    /// Waits until `check` is true, or fails with what the page logged.
    pub async fn wait_for(
        &self,
        what: &str,
        mut check: impl AsyncFnMut() -> Result<bool>,
    ) -> Result<()> {
        let start = Instant::now();
        while !check().await? {
            if start.elapsed() > TIMEOUT {
                let log = self.log.lock().unwrap().join("\n");
                return Err(format!("timed out waiting for {what}\n{log}").into());
            }
            sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    }

    /// The value of an expression, or of what it promises.
    pub async fn evaluate<T: DeserializeOwned>(&self, expression: &str) -> Result<T> {
        Ok(self
            .tab
            .evaluate_expression(expression)
            .await?
            .into_value()?)
    }

    /// A picture of the page to `height`: the message is at 500 and below.
    pub async fn screenshot(&self, height: u32) -> Result<Vec<u8>> {
        let clip = Clip {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: height.into(),
            scale: 1.0,
        };
        let params = ScreenshotParams::builder()
            .format(CaptureScreenshotFormat::Png)
            .clip(clip)
            .build();
        Ok(self.tab.screenshot(params).await?)
    }

    /// Chooses a file with these contents, as [`Page::choose`].
    pub async fn choose_contents(&self, selector: &str, contents: &[u8]) -> Result<()> {
        // Kept: the page may read it at any time.
        let file = tempfile::Builder::new()
            .suffix(".rpak")
            .tempfile_in(self.browser.dir.path())?;
        let (_, path) = file.keep()?;
        std::fs::write(&path, contents)?;
        self.choose(selector, &path).await
    }

    /// Chooses `file` in the input `selector` matches.
    pub async fn choose(&self, selector: &str, file: &Path) -> Result<()> {
        let input = self.tab.find_element(selector).await?;
        let params = SetFileInputFilesParams::builder()
            .file(file.to_string_lossy())
            .backend_node_id(input.backend_node_id)
            .build()?;
        self.tab.execute(params).await?;
        Ok(())
    }

    pub async fn close(self) -> Result<()> {
        Ok(self.tab.close().await?)
    }
}
