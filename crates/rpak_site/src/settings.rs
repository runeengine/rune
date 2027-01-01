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

/// What the fields are called in the table.
const FIELDS: [&str; 3] = ["entry", "cross-origin-isolated", "network"];

impl Settings {
    /// The fields in the table of the manifest `toml` that are not known, which whoever makes a game
    /// may have misspelled.
    pub fn unknown_fields(toml: &str) -> Result<Vec<String>, toml::de::Error> {
        let manifest: toml::Table = toml::from_str(toml)?;
        let table = manifest
            .get("runtime")
            .and_then(|runtime| runtime.get(crate::RUNTIME_NAME))
            .and_then(toml::Value::as_table);
        let fields = table.into_iter().flat_map(toml::Table::keys);
        Ok(fields
            .filter(|field| !FIELDS.contains(&field.as_str()))
            .cloned()
            .collect())
    }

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

    #[test]
    fn misspelled_fields_are_found() {
        let unknown = |table: &str| Settings::unknown_fields(table).unwrap();
        assert!(unknown("[project]\n[runtime.rune]\na = 1").is_empty());
        let all = "[runtime.html]\nentry = \"a\"\ncross-origin-isolated = true\nnetwork = true\n";
        assert!(unknown(all).is_empty());
        let wrong = format!("{all}cross_origin_isolated = true");
        assert_eq!(unknown(&wrong), ["cross_origin_isolated"]);
    }
}
