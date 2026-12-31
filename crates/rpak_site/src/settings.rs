use serde::Deserialize;

/// The table `[runtime.html]` of a project's manifest.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    /// The page to open, by its path in `assets`.
    pub entry: String,
    /// Whether to send the headers that shared memory, and so threads, needs.
    pub cross_origin_isolated: bool,
    /// Whether the game may connect to other sites.
    pub network: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            entry: "index.html".to_owned(),
            cross_origin_isolated: false,
            network: false,
        }
    }
}

impl Settings {
    /// Reads them from the manifest of a project, `rune.toml` or `rpak.toml`. Fields that are not
    /// known are ignored: `[compat]` says whether the host is new enough.
    pub fn from_manifest(toml: &str) -> Result<Self, toml::de::Error> {
        #[derive(Deserialize)]
        struct Manifest {
            #[serde(default)]
            runtime: Runtime,
        }
        #[derive(Default, Deserialize)]
        struct Runtime {
            #[serde(default)]
            html: Settings,
        }
        toml::from_str::<Manifest>(toml).map(|manifest| manifest.runtime.html)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_is_optional() {
        let read = |table: &str| Settings::from_manifest(&format!("[project]\n{table}"));
        assert_eq!(read(""), Ok(Settings::default()));
        assert_eq!(read("[runtime.rune]\na = 1"), Ok(Settings::default()));
        assert_eq!(
            read("[runtime.html]\nentry = \"a/b.html\"\ncross-origin-isolated = true\nnew = 1"),
            Ok(Settings {
                entry: "a/b.html".to_owned(),
                cross_origin_isolated: true,
                network: false,
            })
        );
        read("[runtime.html]\nnetwork = \"yes\"").unwrap_err();
    }
}
