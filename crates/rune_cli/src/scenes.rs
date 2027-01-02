//! The scenes of a project, `scenes/<name>.toml`, read and checked by the schemas of what is in them (see
//! `docs/spec/rpak.md`).

use crate::config::{Assets, Purpose};
use crate::failures::Failures;
use rmod::{ConfigSchema, item_key};
use rpak::{Action, PartOfMod, When};
use rune_manifest::{COMPONENTS, CONFIG_KEYWORDS, MANIFEST_FILE_NAME, RUNTIME_NAME, Scene};
use scribe::ResolvedMod;
use scribe::output::Failure;
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// The scenes of the project in `project_dir` with `mods`, as the runtime gets them, or `None` if it has none.
///
/// Fails if a scene has something that is not there, or whose values do not fit its schema or name assets that are
/// not there for `purpose`, and says all that is wrong, not only the first.
pub fn read(
    project_dir: &Path,
    mods: &[(String, ResolvedMod)],
    purpose: Purpose,
) -> Result<Option<Value>, Failures> {
    // What is not about one scene.
    let invalid = |e: String| Failure::new("invalid-scene", e);
    let files = rpak::read_scenes(project_dir).map_err(|e| invalid(e.to_string()))?;
    if files.is_empty() {
        return Ok(None);
    }
    let manifest = rune_manifest::read_manifest(project_dir)?;
    let mut errors = Vec::new();
    let mut scenes = BTreeMap::new();
    for (name, text) in &files {
        match Scene::parse(text) {
            Ok(scene) => {
                scenes.insert(name.clone(), scene);
            }
            Err(more) => {
                let path = rpak::scene_path(name);
                errors.extend(more.iter().map(|e| in_file(&path, e)));
            }
        }
    }
    let mut checker = Checker {
        others: manifest.compat.runtimes().map(|(name, _)| name).collect(),
        mods: BTreeMap::new(),
        rune: BTreeMap::new(),
        assets: Arc::new(Assets::new(project_dir, purpose)),
    };
    for (name, schema) in COMPONENTS {
        checker
            .rune
            .insert(name.to_owned(), checker.parse(schema).map_err(invalid)?);
    }
    for (_, module) in mods {
        if let Some(alias) = &module.alias {
            checker
                .mods
                .insert(alias, Module::new(module).map_err(invalid)?);
        }
    }
    for (name, scene) in &scenes {
        let path = rpak::scene_path(name);
        for (index, entity) in scene.entities.iter().enumerate() {
            let entity_is = entity.describe(index);
            let found = checker.check(entity).map_err(invalid)?;
            errors.extend(
                found
                    .iter()
                    .map(|e| in_file(&path, format!("{entity_is}: {e}"))),
            );
        }
    }
    errors.extend(check_named(&files, &scenes));
    if !errors.is_empty() {
        return Err(Failures(errors));
    }
    let json = rune_manifest::scenes_to_json(&scenes, |alias| {
        checker.mods.get(alias).map(|module| module.name)
    });
    Ok(Some(json.map_err(invalid)?))
}

/// `error`, which is in the scene at `path`.
fn in_file(path: &str, error: impl std::fmt::Display) -> Failure {
    Failure::new("invalid-scene", format!("{path}: {error}")).file(path)
}

/// What is wrong with the scenes that those in `scenes` name: one may not be in `files`, or have itself in it.
fn check_named(files: &BTreeMap<String, String>, scenes: &BTreeMap<String, Scene>) -> Vec<Failure> {
    let mut errors = Vec::new();
    for (name, scene) in scenes {
        for (index, entity) in scene.entities.iter().enumerate() {
            let Some(inner) = &entity.scene else {
                continue;
            };
            let error = if !files.contains_key(inner) {
                format!("there is no scene `{inner}`, but {}", listed(files.keys()))
            } else if let Some(way) = way_to(scenes, inner, name) {
                let way: Vec<_> = way.iter().map(|name| format!("`{name}`")).collect();
                format!(
                    "`{name}` would be in itself: it has {}",
                    way.join(", which has ")
                )
            } else {
                continue;
            };
            let (path, entity) = (rpak::scene_path(name), entity.describe(index));
            errors.push(in_file(&path, format!("{entity}: `scene`: {error}")));
        }
    }
    errors
}

/// The scenes that lead from `from` to `to`, each in the one before, with both of them. None if `to` is not in `from`.
fn way_to<'a>(
    scenes: &'a BTreeMap<String, Scene>,
    from: &'a str,
    to: &str,
) -> Option<Vec<&'a str>> {
    // Those that were found, with the one that they were found in.
    let mut found = BTreeMap::from([(from, None)]);
    let mut next = vec![from];
    while let Some(name) = next.pop() {
        if name == to {
            let mut way: Vec<_> =
                std::iter::successors(Some(name), |name| found.get(name).copied().flatten())
                    .collect();
            way.reverse();
            return Some(way);
        }
        let entities = scenes
            .get(name)
            .into_iter()
            .flat_map(|scene| &scene.entities);
        for inner in entities.filter_map(|entity| entity.scene.as_deref()) {
            if !found.contains_key(inner) {
                found.insert(inner, Some(name));
                next.push(inner);
            }
        }
    }
    None
}

/// What the components in scenes are checked by.
struct Checker<'a> {
    /// The runtimes that the project names.
    others: Vec<&'a str>,
    /// By alias.
    mods: BTreeMap<&'a str, Module<'a>>,
    /// The components that Rune has.
    rune: BTreeMap<String, ConfigSchema>,
    assets: Arc<Assets>,
}

/// A mod that scenes can name, with its components.
struct Module<'a> {
    name: &'a str,
    dir: &'a Path,
    manifest: rmod::Manifest,
    /// Those that were needed.
    schemas: BTreeMap<String, ConfigSchema>,
}

impl<'a> Module<'a> {
    fn new(module: &'a ResolvedMod) -> Result<Self, String> {
        Ok(Self {
            name: &module.name,
            dir: &module.dir,
            manifest: rmod::Manifest::from_mod_dir(&module.dir).map_err(|e| e.to_string())?,
            schemas: BTreeMap::new(),
        })
    }
}

impl Checker<'_> {
    fn parse(&self, schema: &str) -> Result<ConfigSchema, String> {
        let assets = Arc::clone(&self.assets);
        let check = move |kind: &str, path: &str| assets.check(kind, path);
        ConfigSchema::parse(schema, CONFIG_KEYWORDS, check)
    }

    /// All that is wrong with `entity`. Fails if that cannot be told.
    fn check(&mut self, entity: &rpak::Entity) -> Result<Vec<String>, String> {
        let mut errors = Vec::new();
        for (runtime, components) in &entity.runtimes {
            if runtime != RUNTIME_NAME {
                // Most likely it is mistyped.
                if !self.others.contains(&runtime.as_str()) {
                    errors.push(format!(
                        "there is no `{runtime}`: an entity has `name`, `scene`, `mods` and `{RUNTIME_NAME}`, or another \
                         runtime that [compat] in {MANIFEST_FILE_NAME} names"
                    ));
                }
                continue;
            }
            for (component, values) in components {
                let path = format!("{runtime}.{}", item_key(component));
                match self.rune.get(component) {
                    Some(schema) => check_values(&mut errors, schema, values, &path, ""),
                    None => errors.push(format!(
                        "there is no `{path}`: Rune has {}",
                        listed(self.rune.keys())
                    )),
                }
            }
        }
        for (alias, components) in &entity.mods {
            if !self.mods.contains_key(alias.as_str()) {
                errors.push(format!(
                    "`mods.{}`: {}",
                    item_key(alias),
                    self.no_such_mod()
                ));
                continue;
            }
            for (component, values) in components {
                let path = format!("mods.{alias}.{}", item_key(component));
                self.load(alias, component)?;
                let module = &self.mods[alias.as_str()];
                let name = module.name;
                match module.schemas.get(component) {
                    Some(schema) => {
                        check_values(
                            &mut errors,
                            schema,
                            values,
                            &path,
                            &format!(", for `{name}`"),
                        );
                    }
                    None => errors.push(format!(
                        "there is no `{path}`: `{name}` has {}",
                        listed(module.manifest.components.keys())
                    )),
                }
            }
        }
        for When { signal, actions } in &entity.on {
            let found = self.check_part(signal, "signal", |info| info.signals.keys().collect());
            errors.extend(found.map(|e| format!("`on.{signal}`: {e}")));
            for action in actions {
                let (action, found) = match action {
                    Action::OfEntity { action, .. } => (
                        action.to_string(),
                        self.check_part(action, "action", |info| info.actions.keys().collect()),
                    ),
                    Action::OfMod { alias, name } => (
                        format!("mods.{}.{}", item_key(alias), item_key(name)),
                        self.check_mod_action(alias, name),
                    ),
                };
                errors.extend(found.map(|e| format!("`on.{signal}`: `{action}`: {e}")));
            }
        }
        Ok(errors)
    }

    /// What is wrong with `part`, if its component is there but has no such `kind`. `names` gives those that it has.
    fn check_part(
        &self,
        part: &PartOfMod,
        kind: &str,
        names: impl Fn(&rmod::ComponentInfo) -> Vec<&String>,
    ) -> Option<String> {
        let module = self.mods.get(part.alias.as_str())?;
        let names = names(module.manifest.components.get(&part.component)?);
        if names.contains(&&part.name) {
            return None;
        }
        let (name, component) = (module.name, &part.component);
        let others = listed(names.into_iter());
        Some(format!(
            "`{name}` has no such {kind} for `{component}`, but {others}"
        ))
    }

    /// What is wrong with `action` of the whole mod `alias`.
    fn check_mod_action(&self, alias: &str, action: &str) -> Option<String> {
        let Some(module) = self.mods.get(alias) else {
            return Some(self.no_such_mod());
        };
        let actions = &module.manifest.actions;
        if actions.contains_key(action) {
            return None;
        }
        let (name, others) = (module.name, listed(actions.keys()));
        Some(format!("`{name}` has no such action itself, but {others}"))
    }

    fn no_such_mod(&self) -> String {
        format!(
            "there is no such mod in [mods] of {MANIFEST_FILE_NAME}, which has {}",
            listed(self.mods.keys())
        )
    }

    /// Reads the schema of `component` of the mod `alias`, if there is one and it was not read yet.
    fn load(&mut self, alias: &str, component: &str) -> Result<(), String> {
        let module = &self.mods[alias];
        let Some(info) = module.manifest.components.get(component) else {
            return Ok(());
        };
        if module.schemas.contains_key(component) {
            return Ok(());
        }
        let path = module.dir.join(&info.schema);
        let schema =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let schema = self
            .parse(&schema)
            .map_err(|e| format!("invalid schema {}: {e}", path.display()))?;
        let module = self.mods.get_mut(alias).expect("it was just there");
        module.schemas.insert(component.to_owned(), schema);
        Ok(())
    }
}

/// Adds to `errors` what is wrong with `values`, those of the component at `path`. `whose` is put after each.
fn check_values(
    errors: &mut Vec<String>,
    schema: &ConfigSchema,
    values: &Map<String, Value>,
    path: &str,
    whose: &str,
) {
    let found = schema.validate(&Value::Object(values.clone())).err();
    for error in found.unwrap_or_default() {
        let item = match error.item.as_str() {
            "" => path.to_owned(),
            item => format!("{path}.{item}"),
        };
        errors.push(format!("`{item}`: {}{whose}", error.message));
    }
}

/// `names` as text, or `none`.
fn listed(names: impl Iterator<Item = impl std::fmt::Display>) -> String {
    let names: Vec<_> = names.map(|name| format!("`{name}`")).collect();
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}
