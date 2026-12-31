//! The sites that use the accounts.

use registry_core::TokenHash;
use registry_core::scopes::is_valid_name;
use std::collections::BTreeMap;

/// Shortest key accepted, in characters: a random one of 128 bits in hexadecimal.
const MIN_KEY_LEN: usize = 32;

/// A site that people sign in to with their account here, such as a registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub name: String,
    /// Its address as browsers reach it, without a trailing `/`. Codes are sent nowhere else.
    pub url: String,
    key: TokenHash,
}

/// The sites that the server knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sites(Vec<Site>);

impl Sites {
    /// Reads `<name>=<URL>` and `<name>=<key>` of each site, both separated by commas. Every site
    /// needs a key of its own. Errors do not quote keys.
    pub fn parse(urls: &str, keys: &str) -> Result<Self, String> {
        let urls = pairs(urls).map_err(|entry| format!("`{entry}` is not `<name>=<URL>`"))?;
        let mut keys =
            pairs(keys).map_err(|_| "the keys of the sites are not `<name>=<key>`".to_owned())?;
        let mut sites: Vec<Site> = Vec::new();
        for (name, url) in urls {
            if !is_valid_name(name) {
                return Err(format!("`{name}` cannot name a site"));
            }
            let parsed = url::Url::parse(url).map_err(|e| format!("`{url}`: {e}"))?;
            if !matches!(parsed.scheme(), "http" | "https")
                || parsed.query().is_some()
                || parsed.fragment().is_some()
            {
                return Err(format!("`{url}` is not the address of a site"));
            }
            let key = keys
                .remove(name)
                .ok_or_else(|| format!("the site `{name}` has no key"))?;
            if key.len() < MIN_KEY_LEN {
                return Err(format!(
                    "the key of the site `{name}` is shorter than {MIN_KEY_LEN} characters"
                ));
            }
            let key = TokenHash::of(key);
            if let Some(other) = sites.iter().find(|site| site.key == key) {
                return Err(format!(
                    "the sites `{}` and `{name}` have the same key",
                    other.name
                ));
            }
            sites.push(Site {
                name: name.to_owned(),
                url: url.trim_end_matches('/').to_owned(),
                key,
            });
        }
        match keys.keys().next() {
            Some(name) => Err(format!("there is a key for `{name}`, which is not a site")),
            None => Ok(Self(sites)),
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Site> {
        self.0.iter()
    }

    pub fn named(&self, name: &str) -> Option<&Site> {
        self.0.iter().find(|site| site.name == name)
    }

    /// The site with `key`. Hashes are compared, whose timing tells nothing of a key.
    pub fn with_key(&self, key: &str) -> Option<&Site> {
        let key = TokenHash::of(key);
        self.0.iter().find(|site| site.key == key)
    }
}

/// `<name>=<value>` separated by commas. Fails with one that is not, or whose name is there twice.
fn pairs(s: &str) -> Result<BTreeMap<&str, &str>, &str> {
    let mut pairs = BTreeMap::new();
    for entry in s.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let (name, value) = entry.split_once('=').ok_or(entry)?;
        if value.is_empty() || pairs.insert(name, value).is_some() {
            return Err(entry);
        }
    }
    Ok(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sites() {
        let (a, b) = ("a".repeat(32), "b".repeat(32));
        let keys = format!("rmod={a}, rpak={b}");
        let sites = Sites::parse("rmod=https://mods.test/,rpak=http://127.0.0.1:8081", &keys);
        let sites = sites.unwrap();
        assert_eq!(sites.named("rmod").unwrap().url, "https://mods.test");
        assert_eq!(sites.with_key(&b).unwrap().name, "rpak");
        assert_eq!(sites.with_key("other"), None);
        assert_eq!(Sites::parse("", "").unwrap(), Sites::default());
    }

    #[test]
    fn refuses_mistakes_without_quoting_keys() {
        let key = "k".repeat(32);
        let short = "s".repeat(31);
        for (urls, keys, says) in [
            ("rmod", "", "not `<name>=<URL>`"),
            ("rmod=https://a.test,rmod=https://b.test", "", "not `<name>"),
            ("R=https://a.test", "", "cannot name"),
            ("rmod=ftp://a.test", "", "not the address"),
            ("rmod=https://a.test?x", "", "not the address"),
            ("rmod=https://a.test", "", "has no key"),
            ("rmod=https://a.test", &format!("rmod={short}"), "shorter"),
            ("rmod=https://a.test", &key, "not `<name>=<key>`"),
            ("", &format!("rmod={key}"), "not a site"),
            (
                "rmod=https://a.test,rpak=https://b.test",
                &format!("rmod={key},rpak={key}"),
                "the same key",
            ),
        ] {
            let error = Sites::parse(urls, keys).unwrap_err();
            assert!(error.contains(says), "{error}");
            assert!(!error.contains(&key) && !error.contains(&short), "{error}");
        }
    }
}
