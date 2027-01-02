//! What `rune-html` is told, apart from the window itself, which takes CEF to build.

use std::ffi::OsString;
use std::path::PathBuf;

/// What `rune` starts the window with.
#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    /// The page of the game.
    pub url: String,
    /// The directory of its saves and cache.
    pub store: PathBuf,
    pub title: String,
    /// Whether keys reload the page and open the developer tools, for whoever makes the game.
    pub author: bool,
}

impl Args {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let (mut url, mut store, mut title, mut author) = (None, None, None, false);
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let mut value = || {
                args.next()
                    .ok_or(format!("{} needs a value", arg.display()))
            };
            let text = |value: OsString| {
                let error = |value: OsString| format!("{} is not UTF-8", value.display());
                value.into_string().map_err(error)
            };
            match arg.to_str() {
                Some("--url") => url = Some(text(value()?)?),
                Some("--store") => store = Some(PathBuf::from(value()?)),
                Some("--title") => title = Some(text(value()?)?),
                Some("--author") => author = true,
                _ => return Err(format!("unknown argument {}", arg.display())),
            }
        }
        let url = url.ok_or("--url is missing")?;
        if origin(&url).is_none() {
            return Err(format!("{url} is not an address of http"));
        }
        let store = store.ok_or("--store is missing")?;
        if !store.is_absolute() {
            return Err(format!("{} is not absolute", store.display()));
        }
        Ok(Self {
            url,
            store,
            title: title.ok_or("--title is missing")?,
            author,
        })
    }
}

/// The part of `url`, as Chromium writes it, that says whose page it is. Only games are at `http`.
pub fn origin(url: &str) -> Option<&str> {
    const SCHEME: &str = "http://";
    let rest = url.strip_prefix(SCHEME)?;
    let host = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    (host > 0).then(|| &url[..SCHEME.len() + host])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        Args::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn everything_but_author_is_needed() {
        let all = ["--url", "http://a:1/", "--store", "/s", "--title", "A"];
        let args = parse(&all).unwrap();
        assert_eq!(args.url, "http://a:1/");
        assert!(!args.author);
        for missing in [0, 2, 4] {
            let mut args = all.to_vec();
            args.drain(missing..missing + 2);
            parse(&args).unwrap_err();
        }
        parse(&["--url"]).unwrap_err();
        parse(&["--no-sandbox"]).unwrap_err();
        parse(&["--url", "http://a/", "--store", "s", "--title", "A"]).unwrap_err();
    }

    #[test]
    fn another_host_or_port_is_another_origin() {
        assert_eq!(origin("http://a:1/b?c"), Some("http://a:1"));
        assert_eq!(origin("http://a:1"), Some("http://a:1"));
        assert_eq!(origin("http://a:1?b"), Some("http://a:1"));
        assert_ne!(origin("http://a:1@b/"), Some("http://a:1"));
        assert_ne!(origin("http://a:12/"), Some("http://a:1"));
        for other in ["https://a:1/", "file:///a", "http://", "data:,http://a:1/"] {
            assert_eq!(origin(other), None);
        }
    }
}
