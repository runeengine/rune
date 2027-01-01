//! What each mod of a project gets as its config: what the project writes, and what mods write in the configs
//! of those they depend on (see `docs/spec/rpak.md`).

use crate::{Item, Manifest, item_key};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Limits, since mods come from anyone: each could pass on several times what it was given. This is of all
/// configs of a project.
const MAX_SIZE: usize = 32 * 1024 * 1024;
/// JSON is commonly read to a depth of 128.
const MAX_DEPTH: usize = 100;

/// The configs of the mods of a project, by the mods' own names.
#[derive(Debug, Clone, PartialEq)]
pub struct Configs {
    values: BTreeMap<String, Value>,
    written: BTreeMap<String, Written>,
}

/// Who writes an item of a config.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Writer {
    /// The project, in its file for the mod.
    Project,
    /// The mod of this name, in its `rmod.toml`.
    Mod(String),
}

/// Why the mods of a project cannot be given configs, whatever the schemas say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassError {
    /// Two write the same `item` of the config of `name`.
    TwoWriters {
        name: String,
        item: Item,
        writers: [Writer; 2],
    },
    /// `by` writes something in the config of `name`, which takes none.
    TakesNoConfig { by: String, name: String },
    /// Each of these passes on what the one before it is given, and the first what the last is.
    Circle(Vec<String>),
    /// A mod, which `origin` names, writes `item` of the config of `name`, or something in it, which only the
    /// project decides.
    ProjectOnly {
        name: String,
        item: Item,
        origin: Box<Origin>,
    },
    /// The configs would be too large with that of `name`, or nested too deep.
    TooLarge { name: String },
}

impl fmt::Display for PassError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TwoWriters {
                name,
                item,
                writers,
            } => match writers {
                [Writer::Mod(a), Writer::Mod(b)] => write!(
                    f,
                    "`{a}` and `{b}` cannot be used together: both write `{item}` of `{name}`"
                ),
                [Writer::Mod(by), Writer::Project] | [Writer::Project, Writer::Mod(by)] => write!(
                    f,
                    "the project cannot write `{item}` of `{name}`: it is already written by `{by}`"
                ),
                [Writer::Project, Writer::Project] => {
                    write!(f, "the project writes `{item}` of `{name}` twice")
                }
            },
            Self::TakesNoConfig { by, name } => {
                write!(f, "`{by}` configures `{name}`, which takes no config")
            }
            Self::Circle(names) => write!(
                f,
                "these mods pass their configs on in a circle: `{}`",
                names.join("`, `")
            ),
            Self::ProjectOnly { name, item, origin } => {
                write!(f, "only the project can decide `{item}` of `{name}`, but ")?;
                match &origin.writer {
                    Some(Writer::Mod(by)) => write!(f, "`{by}` writes ")?,
                    _ => f.write_str("another writes ")?,
                }
                if origin.name == *name && origin.path == item.parts() {
                    return f.write_str("it");
                }
                write!(
                    f,
                    "`{}` of `{}`",
                    show_path(&Value::Null, &origin.path),
                    origin.name
                )?;
                if origin.through.is_empty() {
                    return Ok(());
                }
                write!(
                    f,
                    ", which is passed on through `{}`",
                    origin.through.join("`, `")
                )
            }
            Self::TooLarge { name } => write!(
                f,
                "the config of `{name}` is too large or nested too deep, with all that is passed to it"
            ),
        }
    }
}

impl std::error::Error for PassError {}

/// Where something in a config comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The mod whose config it was written in.
    pub name: String,
    /// The keys, and places in lists, that lead to it there.
    pub path: Vec<String>,
    /// Who wrote it, or `None` if nobody did.
    pub writer: Option<Writer>,
    /// The mods that passed it on, the first being the one that has it in its own config.
    pub through: Vec<String>,
}

/// What is written in the config of a mod.
#[derive(Debug, Clone, Default, PartialEq)]
struct Written {
    items: BTreeMap<Item, (Writer, Source)>,
    /// Tables without anything in them. They are no items, but are there if nothing else is.
    empty: BTreeSet<(Vec<String>, Writer)>,
}

#[derive(Debug, Clone, PartialEq)]
enum Source {
    Value(Value),
    /// The item `from` of the writer's own config, or else `fallback`.
    Bound {
        from: Item,
        fallback: Option<Value>,
    },
}

impl Configs {
    /// Works out the configs of `mods`, all those of a project: their manifests, each with what the project
    /// writes in the config of that mod, if it does.
    ///
    /// Each item may have one writer only. Whether the configs fit the schemas of the mods is not checked.
    pub fn new<'a>(
        mods: impl IntoIterator<Item = (&'a Manifest, Option<Map<String, Value>>)>,
    ) -> Result<Self, Vec<PassError>> {
        let mut manifests = BTreeMap::new();
        let mut files = BTreeMap::new();
        for (manifest, file) in mods {
            let name = manifest.module.name.as_str();
            manifests.insert(name, manifest);
            files.insert(name, file.unwrap_or_default());
        }
        let mut errors = Vec::new();
        let mut configs = Self {
            values: BTreeMap::new(),
            written: BTreeMap::new(),
        };
        let takes_config = manifests.iter().filter(|(_, m)| m.config.is_some());
        for (name, _) in takes_config {
            let mut written = Written::default();
            let file = files.remove(name).unwrap_or_default();
            let error = |(item, writers)| PassError::TwoWriters {
                name: (*name).to_owned(),
                item,
                writers,
            };
            written.write_all(file, &mut Vec::new(), &Writer::Project, &BTreeMap::new());
            for (by, manifest) in &manifests {
                if let Some(dependency) = manifest.dependencies.get(*name) {
                    let by = Writer::Mod((*by).to_owned());
                    let mut more = Written::default();
                    let config = dependency.config.clone();
                    more.write_all(config, &mut Vec::new(), &by, &dependency.bind);
                    more.bind(&dependency.config, &by, &dependency.bind);
                    errors.extend(written.add(more).map(error));
                }
            }
            errors.extend(written.nested().map(error));
            configs.written.insert((*name).to_owned(), written);
        }
        for (by, manifest) in &manifests {
            for (name, dependency) in &manifest.dependencies {
                let other = manifests.get(name.as_str());
                if !dependency.is_config_empty() && other.is_some_and(|m| m.config.is_none()) {
                    errors.push(PassError::TakesNoConfig {
                        by: (*by).to_owned(),
                        name: name.clone(),
                    });
                }
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let mut size = 0;
        for name in configs.order().map_err(|e| vec![e])? {
            let value = configs.value(&name, &mut size).map_err(|e| vec![e])?;
            configs.values.insert(name, value);
        }
        Ok(configs)
    }

    /// The config of the mod `name`: an object, or `None` if it takes none.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    /// The names of the mods that take a config, so that each comes after those that pass it what they
    /// were given.
    fn order(&self) -> Result<Vec<String>, PassError> {
        // By each mod, those that pass it something on.
        let mut from: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (name, written) in &self.written {
            let bound = written.items.values().filter_map(|(by, source)| match by {
                Writer::Mod(by) if matches!(source, Source::Bound { .. }) => Some(by.as_str()),
                _ => None,
            });
            from.insert(name, bound.collect());
        }
        let mut to: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (name, from) in &from {
            for other in from {
                to.entry(other).or_default().push(name);
            }
        }
        let mut order = Vec::new();
        let ready = from.iter().filter(|(_, from)| from.is_empty());
        let mut ready: Vec<&str> = ready.map(|(name, _)| *name).collect();
        while let Some(name) = ready.pop() {
            from.remove(name);
            for other in to.get(name).into_iter().flatten() {
                let left = from.get_mut(other).expect("it waits for this one");
                left.remove(name);
                if left.is_empty() {
                    ready.push(other);
                }
            }
            order.push(name.to_owned());
        }
        let Some(mut name) = from.keys().next().copied() else {
            return Ok(order);
        };
        // Each that is left waits for another that is, so going back leads into a circle.
        let mut seen = Vec::new();
        while !seen.contains(&name) {
            seen.push(name);
            name = from[name].first().expect("it was not ready");
        }
        let start = seen.iter().position(|other| *other == name);
        let mut circle: Vec<_> = seen[start.expect("it was seen")..].to_vec();
        circle.reverse();
        Err(PassError::Circle(
            circle.into_iter().map(str::to_owned).collect(),
        ))
    }

    /// Puts together the config of `name`, once those are there that it is passed something of. `size` is
    /// that of all so far.
    fn value(&self, name: &str, size: &mut usize) -> Result<Value, PassError> {
        let too_large = || PassError::TooLarge {
            name: name.to_owned(),
        };
        let written = &self.written[name];
        let mut config = Map::new();
        for (item, (by, source)) in &written.items {
            let value = match source {
                Source::Value(value) => Some(value),
                Source::Bound { from, fallback } => {
                    self.passed(by, from.parts()).or(fallback.as_ref())
                }
            };
            let Some(value) = value else { continue };
            *size += item.parts().iter().map(String::len).sum::<usize>() + self::size(value);
            if *size > MAX_SIZE || item.parts().len() + depth(value) > MAX_DEPTH {
                return Err(too_large());
            }
            let (key, tables) = item.parts().split_last().expect("an item has a key");
            let table = table(&mut config, tables).expect("no item is in another");
            table.insert(key.clone(), value.clone());
        }
        for (path, _) in &written.empty {
            if path.len() > MAX_DEPTH {
                return Err(too_large());
            }
            // Unless something else is there.
            table(&mut config, path);
        }
        Ok(Value::Object(config))
    }

    /// What `by` has at `path` of its own config.
    fn passed(&self, by: &Writer, path: &[String]) -> Option<&Value> {
        let Writer::Mod(by) = by else { return None };
        let mut value = self.values.get(by)?;
        for part in path {
            value = value.get(part)?;
        }
        Some(value)
    }

    /// Where what is at `path`, the keys and places in lists, in the config of the mod `name` comes from. If
    /// nothing is there, that is where it would come from.
    pub fn origin(&self, name: &str, path: &[String]) -> Origin {
        let mut origin = Origin {
            name: name.to_owned(),
            path: path.to_vec(),
            writer: None,
            through: Vec::new(),
        };
        // It ends, since configs are not passed on in a circle.
        while let Some((item, writer, source)) = self.writer(&origin) {
            let (Writer::Mod(by), Source::Bound { from, fallback }) = (writer, source) else {
                origin.writer = Some(writer.clone());
                break;
            };
            if fallback.is_some() && self.passed(writer, from.parts()).is_none() {
                origin.writer = Some(writer.clone());
                break;
            }
            let rest = origin.path.split_off(item.parts().len());
            origin.path = from.parts().iter().cloned().chain(rest).collect();
            origin.name.clone_from(by);
            origin.through.insert(0, by.clone());
        }
        origin
    }

    /// Checks that no mod writes `items` of the config of the mod `name`, or anything in them: those that
    /// [only the project decides](https://github.com/runeengine/rune/blob/main/docs/spec/rmod.md#items-that-only-the-project-decides).
    /// What mods pass on is followed to who wrote it.
    ///
    /// This does not depend on what the project writes: a value that a mod has in case that it is given none counts
    /// too.
    pub fn check_project_only(&self, name: &str, items: &[Item]) -> Vec<PassError> {
        let mut errors = Vec::new();
        for item in items {
            let mut seen = BTreeSet::new();
            let mut left = vec![Origin {
                name: name.to_owned(),
                path: item.parts().to_vec(),
                writer: None,
                through: Vec::new(),
            }];
            while let Some(at) = left.pop() {
                // The same can be passed on in many ways.
                if !seen.insert((at.name.clone(), at.path.clone())) {
                    continue;
                }
                let (by_mods, passed) = self.written_at(&at);
                left.extend(passed);
                errors.extend(by_mods.into_iter().map(|origin| PassError::ProjectOnly {
                    name: name.to_owned(),
                    item: item.clone(),
                    origin: Box::new(origin),
                }));
            }
        }
        errors
    }

    /// What mods write themselves of what is at `at` or in it, and what they pass on to there, by where they have
    /// that.
    fn written_at(&self, at: &Origin) -> (Vec<Origin>, Vec<Origin>) {
        let (mut by_mods, mut passed) = (Vec::new(), Vec::new());
        let Some(written) = self.written.get(&at.name) else {
            return (by_mods, passed);
        };
        let origin = |path: &[String], writer: &Writer| Origin {
            path: path.to_vec(),
            writer: Some(writer.clone()),
            ..at.clone()
        };
        for (item, (writer, source)) in &written.items {
            let Writer::Mod(by) = writer else { continue };
            let item = item.parts();
            // What of `at` is in the item.
            let rest = if item.starts_with(&at.path) {
                &[]
            } else if let Some(rest) = at.path.strip_prefix(item) {
                rest
            } else {
                continue;
            };
            let value = match source {
                Source::Value(value) => Some(value),
                Source::Bound { from, fallback } => {
                    passed.push(Origin {
                        name: by.clone(),
                        path: [from.parts(), rest].concat(),
                        writer: None,
                        through: [std::slice::from_ref(by), &at.through].concat(),
                    });
                    fallback.as_ref()
                }
            };
            let value = rest
                .iter()
                .fold(value, |value, part| value.and_then(|v| v.get(part)));
            if value.is_some() {
                by_mods.push(origin(&[item, rest].concat(), writer));
            }
        }
        for (path, writer) in &written.empty {
            if matches!(writer, Writer::Mod(_)) && path.starts_with(&at.path) {
                by_mods.push(origin(path, writer));
            }
        }
        (by_mods, passed)
    }

    /// The item that `at` is or is in, and who writes it.
    fn writer(&self, at: &Origin) -> Option<(&Item, &Writer, &Source)> {
        let items = &self.written.get(&at.name)?.items;
        (1..=at.path.len()).find_map(|len| {
            let item = Item::new(at.path[..len].to_vec());
            let (item, (writer, source)) = items.get_key_value(&item)?;
            Some((item, writer, source))
        })
    }

    /// `path`, in the config of the mod `name`, as people write it.
    pub fn show(&self, name: &str, path: &[String]) -> String {
        show_path(self.get(name).unwrap_or(&Value::Null), path)
    }
}

impl Written {
    /// Writes all items of `table`, which is at `path`, but those that are in `bound` or below.
    fn write_all(
        &mut self,
        table: Map<String, Value>,
        path: &mut Vec<String>,
        by: &Writer,
        bound: &BTreeMap<Item, Item>,
    ) {
        if table.is_empty() && !path.is_empty() {
            self.empty.insert((path.clone(), by.clone()));
        }
        for (key, value) in table {
            path.push(key);
            let item = Item::new(path.clone());
            if !bound.contains_key(&item) {
                if let Value::Object(table) = value {
                    self.write_all(table, path, by, bound);
                } else {
                    self.items.insert(item, (by.clone(), Source::Value(value)));
                }
            }
            path.pop();
        }
    }

    /// Writes the items in `bound`, with what `config` has for them if they get nothing else.
    fn bind(&mut self, config: &Map<String, Value>, by: &Writer, bound: &BTreeMap<Item, Item>) {
        for (item, from) in bound {
            let (first, rest) = item.parts().split_first().expect("an item has a key");
            let fallback = config.get(first);
            let fallback = rest
                .iter()
                .fold(fallback, |value, part| value.and_then(|v| v.get(part)));
            let source = Source::Bound {
                from: from.clone(),
                fallback: fallback.cloned(),
            };
            self.items.insert(item.clone(), (by.clone(), source));
        }
    }

    /// Adds what another writer writes. Returns the items that both do.
    fn add(&mut self, more: Self) -> impl Iterator<Item = (Item, [Writer; 2])> + use<> {
        let mut both = Vec::new();
        for (item, (by, source)) in more.items {
            if let Some((other, _)) = self.items.get(&item) {
                both.push((item, [other.clone(), by]));
            } else {
                self.items.insert(item, (by, source));
            }
        }
        self.empty.extend(more.empty);
        both.into_iter()
    }

    /// The items that another is in, and who writes the two.
    fn nested(&self) -> impl Iterator<Item = (Item, [Writer; 2])> {
        self.items.iter().filter_map(|(item, (by, _))| {
            let parts = item.parts();
            (1..parts.len()).find_map(|len| {
                let outer = Item::new(parts[..len].to_vec());
                let (other, _) = self.items.get(&outer)?;
                Some((outer, [other.clone(), by.clone()]))
            })
        })
    }
}

/// The table at `path` in `config`, made if it is not there. `None` if something else is.
fn table<'a>(
    config: &'a mut Map<String, Value>,
    path: &[String],
) -> Option<&'a mut Map<String, Value>> {
    let mut table = config;
    for part in path {
        let value = table
            .entry(part.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        table = value.as_object_mut()?;
    }
    Some(table)
}

/// About how many bytes `value` takes.
fn size(value: &Value) -> usize {
    8 + match value {
        Value::String(text) => text.len(),
        Value::Array(items) => items.iter().map(size).sum(),
        Value::Object(fields) => fields.iter().map(|(key, v)| key.len() + size(v)).sum(),
        _ => 0,
    }
}

/// How many levels of lists and objects `value` has.
pub(crate) fn depth(value: &Value) -> usize {
    match value {
        Value::Array(items) => 1 + items.iter().map(depth).max().unwrap_or(0),
        Value::Object(fields) => 1 + fields.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// `path` in `config`, the keys and places in lists that lead to something, as people write it: `enemies[2].speed`.
pub(crate) fn show_path(config: &Value, path: &[String]) -> String {
    let mut shown = String::new();
    let mut value = Some(config);
    for part in path {
        if let Some(Value::Array(items)) = value {
            shown += &format!("[{part}]");
            value = part.parse().ok().and_then(|index: usize| items.get(index));
            continue;
        }
        if !shown.is_empty() {
            shown.push('.');
        }
        shown += &item_key(part);
        value = value.and_then(|value| value.get(part));
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The manifest of a mod that takes a config, with `dependencies`.
    fn module(name: &str, dependencies: &str) -> Manifest {
        format!(
            "[mod]\nname = \"{name}\"\nversion = \"1.0.0\"\nentry = \"a.wasm\"\n\
             [config]\nschema = \"a.json\"\n[dependencies]\n{dependencies}"
        )
        .parse()
        .unwrap()
    }

    /// The configs of `mods`, given by name, dependencies and what the project writes.
    fn configs(mods: &[(&str, &str, Value)]) -> Result<Configs, Vec<String>> {
        let manifests: Vec<_> = mods.iter().map(|(n, d, _)| module(n, d)).collect();
        let files = mods.iter().map(|(_, _, file)| file.as_object().cloned());
        Configs::new(manifests.iter().zip(files))
            .map_err(|errors| errors.iter().map(ToString::to_string).collect())
    }

    fn origin(configs: &Configs, name: &str, path: &str) -> (String, Option<Writer>, String) {
        let path: Vec<_> = path.split('.').map(str::to_owned).collect();
        let origin = configs.origin(name, &path);
        let item = configs.show(&origin.name, &origin.path);
        let place = format!("{}: {item}", origin.name);
        (place, origin.writer, origin.through.join(", "))
    }

    const PATHS: &str = "[dependencies.paths]\nversion = \"1\"\n\
        config = { max = 100, diagonal = false, layers.sea.depth = 1 }\n\
        bind = { max = \"limits.paths\", smooth = true }\n";

    #[test]
    fn mods_pass_on_what_they_are_given() {
        let paths = |file| {
            configs(&[
                ("enemies", PATHS, file),
                ("paths", "", json!({ "layers": { "land": { "depth": 0 } } })),
            ])
            .unwrap()
        };
        let layers = json!({ "sea": { "depth": 1 }, "land": { "depth": 0 } });
        // Nothing is made up for `smooth`.
        assert_eq!(
            paths(json!({})).get("paths").unwrap(),
            &json!({ "max": 100, "diagonal": false, "layers": layers })
        );
        let given = paths(json!({ "limits": { "paths": [1, 2] }, "smooth": true }));
        assert_eq!(
            given.get("paths").unwrap(),
            &json!({ "max": [1, 2], "smooth": true, "diagonal": false, "layers": layers })
        );

        let by = || Some(Writer::Mod("enemies".into()));
        for (path, at, writer, through) in [
            (
                "max.1",
                "enemies: limits.paths[1]",
                Some(Writer::Project),
                "enemies",
            ),
            ("diagonal", "paths: diagonal", by(), ""),
            (
                "layers.land",
                "paths: layers.land",
                Some(Writer::Project),
                "",
            ),
            ("other", "paths: other", None, ""),
        ] {
            // A table is not an item.
            let writer = writer.filter(|_| path != "layers.land");
            let expected = (at.to_owned(), writer, through.to_owned());
            assert_eq!(origin(&given, "paths", path), expected);
        }
        let none = paths(json!({}));
        assert_eq!(origin(&none, "paths", "max").1, by());
        let expected = ("enemies: smooth".to_owned(), None, "enemies".to_owned());
        assert_eq!(origin(&none, "paths", "smooth"), expected);
    }

    #[test]
    fn it_goes_on_through_several() {
        let configs = configs(&[
            // The order of the names is not that of the mods.
            (
                "c",
                "b = { version = \"1\", bind.y = \"x\" }",
                json!({ "x": "a.png" }),
            ),
            ("b", "a = { version = \"1\", bind.z.z = \"y\" }", json!({})),
            ("a", "", json!({ "z": {} })),
        ])
        .unwrap();
        assert_eq!(configs.get("a").unwrap(), &json!({ "z": { "z": "a.png" } }));
        let expected = ("c: x".to_owned(), Some(Writer::Project), "c, b".to_owned());
        assert_eq!(origin(&configs, "a", "z.z"), expected);
    }

    #[test]
    fn each_item_has_one_writer() {
        let writes = |what: &str| format!("paths = {{ version = \"1\", {what} }}");
        let both = |a: &str, b: &str, project: Value| {
            configs(&[
                ("a", &writes(a), json!({})),
                ("b", &writes(b), json!({})),
                ("paths", "", project),
            ])
        };
        // Different items, of the same table too.
        let fine = both(
            "config.layers.sea = 1",
            "bind.layers.land = true",
            json!({ "layers": {} }),
        );
        let expected = json!({ "layers": { "sea": 1 } });
        assert_eq!(fine.unwrap().get("paths").unwrap(), &expected);

        for (a, b, project, expected) in [
            // Also with equal values, and if nothing is passed.
            (
                "config.max = 1",
                "config.max = 1",
                json!({}),
                "`a` and `b` cannot be used together: both write `max` of `paths`",
            ),
            (
                "config.max = 1",
                "bind.max = true",
                json!({}),
                "both write `max`",
            ),
            (
                "config.x.y = 1",
                "bind.x = true",
                json!({}),
                "both write `x`",
            ),
            (
                "bind.x.y.z = true",
                "config.x = 1",
                json!({}),
                "both write `x`",
            ),
            (
                "bind.max = true",
                "config = {}",
                json!({ "max": 1 }),
                "the project cannot write `max` of `paths`: it is already written by `a`",
            ),
            (
                "config.x.y = 1",
                "config = {}",
                json!({ "x": 1 }),
                "the project cannot write `x`",
            ),
        ] {
            let errors = both(a, b, project).unwrap_err();
            assert_eq!(errors.len(), 1, "{errors:?}");
            assert!(errors[0].contains(expected), "{expected}: {errors:?}");
        }
    }

    #[test]
    fn what_cannot_be_passed_is_refused() {
        let plain: Manifest = "[mod]\nname = \"paths\"\nversion = \"1.0.0\"\nentry = \"a.wasm\"\n"
            .parse()
            .unwrap();
        let enemies = module("enemies", PATHS);
        let errors = Configs::new([(&enemies, None), (&plain, None)]).unwrap_err();
        assert_eq!(
            errors[0].to_string(),
            "`enemies` configures `paths`, which takes no config"
        );
        // One that is not configured may take none.
        let enemies = module("enemies", "paths = \"1\"");
        let configs_of = Configs::new([(&enemies, None), (&plain, None)]).unwrap();
        assert_eq!(configs_of.get("paths"), None);
        assert_eq!(configs_of.get("enemies"), Some(&json!({})));

        let to = |name: &str, what: &str| format!("{name} = {{ version = \"1\", {what} }}");
        let errors = configs(&[
            ("a", &to("b", "bind.x = true"), json!({})),
            ("b", &to("c", "bind.x = true"), json!({})),
            (
                "c",
                &format!("{}\nd = \"1\"", to("b", "bind.y = true")),
                json!({}),
            ),
            ("d", "", json!({})),
        ])
        .unwrap_err();
        assert_eq!(
            errors,
            ["these mods pass their configs on in a circle: `c`, `b`"]
        );
        // Values that a mod decides are not passed on.
        configs(&[
            ("a", &to("b", "config.x = 1"), json!({})),
            ("b", &to("a", "bind.y = \"x\""), json!({})),
        ])
        .unwrap();
    }

    #[test]
    fn configs_cannot_grow_without_end() {
        // Each passes on twice what it is given.
        let twice = |name: String| {
            format!("{name} = {{ version = \"1\", bind = {{ x.a = \"x\", x.b = \"x\" }} }}")
        };
        let mut mods: Vec<_> = (0..60)
            .map(|i| module(&format!("m{i}"), &twice(format!("m{}", i + 1))))
            .collect();
        mods.push(module("m60", ""));
        let mut files = vec![None; mods.len()];
        files[0] = json!({ "x": 1 }).as_object().cloned();
        let errors = Configs::new(mods.iter().zip(files)).unwrap_err();
        assert!(matches!(errors[..], [PassError::TooLarge { .. }]));

        let deeper = |name: String| format!("{name} = {{ version = \"1\", bind.x.a = \"x\" }}");
        let mut mods: Vec<_> = (0..200)
            .map(|i| module(&format!("m{i}"), &deeper(format!("m{}", i + 1))))
            .collect();
        mods.push(module("m200", ""));
        let mut files = vec![None; mods.len()];
        files[0] = json!({ "x": 1 }).as_object().cloned();
        let errors = Configs::new(mods.iter().zip(files)).unwrap_err();
        assert!(matches!(errors[..], [PassError::TooLarge { .. }]));
    }

    #[test]
    fn only_the_project_decides_some_items() {
        let to = |name: &str, what: &str| format!("{name} = {{ version = \"1\", {what} }}");
        // `a` passes to `b`, which passes to `c`.
        let errors = |a: &str, b: &str, item: &str, file: Value| -> Vec<String> {
            let mods = [
                ("a", &*to("b", a), file.clone()),
                ("b", &*to("c", b), json!({})),
                ("c", "", file),
            ];
            let item = Item::new(item.split('.').map(str::to_owned).collect());
            let errors = configs(&mods).unwrap().check_project_only("c", &[item]);
            errors.iter().map(ToString::to_string).collect()
        };
        for (a, b, item) in [
            ("bind.y = \"x\"", "bind.z = \"y\"", "z"),
            ("bind.y = \"x\"", "bind.z = \"y\"", "z.in"),
            ("bind.y.in = \"x\"", "bind.z = \"y\"", "z"),
            ("config = {}", "bind.z = \"y\"", "z"),
            ("config.y = 1", "config.other = 1", "z"),
            ("config.y.other = 1", "bind.z = \"y\"", "z.in"),
            ("config = {}", "config.z.other = 1", "z.in"),
        ] {
            for file in [json!({}), json!({ "x": 1 })] {
                assert_eq!(errors(a, b, item, file), [""; 0], "{a}, {b}, {item}");
            }
        }
        for (a, b, item, expected) in [
            ("config = {}", "config.z = 1", "z", "but `b` writes it"),
            (
                "config = {}",
                "config.z.in = 1",
                "z",
                "but `b` writes `z.in` of `c`",
            ),
            ("config = {}", "config.z = {}", "z", "but `b` writes it"),
            (
                "config.y = 1",
                "bind.z = \"y\"",
                "z",
                "only the project can decide `z` of `c`, but `a` writes `y` of `b`, which is passed on through `b`",
            ),
            (
                "config.y.in = 1",
                "bind.z = \"y\"",
                "z.in",
                "`a` writes `y.in` of `b`",
            ),
            // In case that the project writes none, whether it does or not.
            (
                "bind.y = \"x\"\nconfig.y = 1",
                "bind.z = \"y\"",
                "z",
                "`a` writes `y` of `b`",
            ),
        ] {
            let a = &a.replace('\n', ", ");
            for file in [json!({}), json!({ "x": 1 })] {
                let errors = errors(a, b, item, file);
                assert_eq!(errors.len(), 1, "{a}, {b}: {errors:?}");
                assert!(
                    errors[0].ends_with(expected) || errors[0].contains(&format!("{expected},")),
                    "{errors:?}"
                );
            }
        }
    }

    #[test]
    fn what_is_passed_on_in_many_ways_is_followed_once() {
        let twice = |name: String| {
            format!("{name} = {{ version = \"1\", bind = {{ x.a = \"x\", x.b = \"x\" }} }}")
        };
        let mut mods: Vec<_> = (0..60)
            .map(|i| module(&format!("m{i}"), &twice(format!("m{}", i + 1))))
            .collect();
        mods.push(module("m60", ""));
        // Nobody writes a value, so nothing is too large.
        let configs = Configs::new(mods.iter().map(|m| (m, None))).unwrap();
        let item = Item::new(vec!["x".to_owned()]);
        assert_eq!(configs.check_project_only("m60", &[item]), []);
    }
}
