//! The `rpak` crate for JavaScript: reads an rpak and checks that this runtime can run it.
//! `ts/worker.ts` does the rest of preparing one.

#![cfg(target_family = "wasm")]

use js_sys::{Array, Object, Reflect, Uint8Array};
use rpak::{Limits, Package, Scene, config_path, config_to_json, scene_path};
use rune_manifest::rune_versions;
use semver::{Version, VersionReq};
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const PROJECT: &str = r#"
/** What `open` returns. */
export interface Project {
  /** What identifies it. */
  name: string;
  /** What to call it where people read it. */
  title: string;
  files: { path: string; data: Uint8Array }[];
  /**
   * In the order they are loaded. `name` is what the runtime calls the mod: its alias, if the project
   * has one for it. `component` is still
   * to be compiled, and not in `files`. `config` is there if the mod takes one.
   */
  mods: { name: string; hash: string; component: Uint8Array; config?: Config }[];
  /** All scenes, in JSON as the runtime takes it. There if the project has any. */
  scenes?: string;
}

/** What a mod is configured with: its own name, which it knows the config by, and JSON. */
export interface Config {
  mod: string;
  json: string;
}
"#;

/// Reads the rpak `archive` and checks that Rune `version` can run it, if one is given.
///
/// Returns a `Project`, as in [`PROJECT`].
#[wasm_bindgen(unchecked_return_type = "Project")]
pub fn open(archive: &[u8], version: Option<String>) -> Result<Object, JsError> {
    let version: Option<Version> = version.map(|version| version.parse()).transpose()?;
    let package = Package::from_archive(archive, Limits::default())?;
    let project = &package.manifest().project;
    check(
        "the project",
        rune_manifest::project_versions(package.manifest())?,
        version.as_ref(),
    )?;

    let entries: Vec<String> = package
        .mods()
        .map(|(alias, module)| Package::entry_path(alias, module))
        .collect();
    let files = Array::new();
    for (path, data) in package.files() {
        if !entries.contains(&path) {
            files.push(&object(&[
                ("path", path.into()),
                ("data", Uint8Array::from(data).into()),
            ]));
        }
    }

    // Whoever packed it checked them by the schemas.
    let mut configs = Vec::new();
    for (alias, module) in package.mods() {
        let file = alias.and_then(|alias| Some((alias, package.configs().get(alias)?)));
        let file = file.map(|(alias, config)| {
            config_to_json(config)
                .map_err(|e| JsError::new(&format!("{}: {e}", config_path(alias))))
        });
        let file = file
            .transpose()?
            .and_then(|config| config.as_object().cloned());
        configs.push((module.manifest(), file));
    }
    let configs = rmod::Configs::new(configs).map_err(|errors| {
        let errors: Vec<_> = errors.iter().map(ToString::to_string).collect();
        JsError::new(&errors.join("\n"))
    })?;

    let mods = Array::new();
    let names = package.mods();
    let names = names.map(|(alias, module)| (alias, module.manifest().module.name.as_str()));
    for (id, (_, module)) in rune_manifest::mod_ids(names)
        .into_iter()
        .zip(package.mods())
    {
        let compat = rune_versions(&module.manifest().compat);
        let compat = compat.map_err(|e| JsError::new(&format!("mod `{id}` {e}")))?;
        check(&format!("mod `{id}`"), compat, version.as_ref())?;
        let mut fields = vec![
            ("name", (&id).into()),
            ("hash", module.content_hash().to_string().into()),
            ("component", Uint8Array::from(module.entry()).into()),
        ];
        let own_name = &module.manifest().module.name;
        if let Some(json) = configs.get(own_name) {
            let config = object(&[("mod", own_name.into()), ("json", json.to_string().into())]);
            fields.push(("config", config.into()));
        }
        mods.push(&object(&fields));
    }
    let mut fields = vec![
        ("name", (&project.name).into()),
        ("title", project.display_name().into()),
        ("files", files.into()),
        ("mods", mods.into()),
    ];
    if let Some(scenes) = scenes(&package)? {
        fields.push(("scenes", scenes.into()));
    }
    Ok(object(&fields))
}

/// The scenes of `package` as the runtime takes them. As the configs, they were checked when it was packed.
fn scenes(package: &Package) -> Result<Option<String>, JsError> {
    if package.scenes().is_empty() {
        return Ok(None);
    }
    let parse = |(name, text): (&String, &String)| {
        let scene = Scene::parse(text)
            .map_err(|e| JsError::new(&format!("{}: {}", scene_path(name), e.join("\n"))))?;
        Ok((name.clone(), scene))
    };
    let scenes = package.scenes().iter().map(parse);
    let scenes = scenes.collect::<Result<BTreeMap<_, _>, JsError>>()?;
    let names: BTreeMap<_, _> = package
        .mods()
        .filter_map(|(alias, module)| Some((alias?, module.manifest().module.name.as_str())))
        .collect();
    let json = rune_manifest::scenes_to_json(&scenes, |alias| names.get(alias).copied());
    Ok(Some(json.map_err(|e| JsError::new(&e))?.to_string()))
}

fn check(
    what: &str,
    requirement: Option<&VersionReq>,
    version: Option<&Version>,
) -> Result<(), JsError> {
    match requirement.zip(version) {
        Some((requirement, version)) if !requirement.matches(version) => Err(JsError::new(
            &format!("{what} needs Rune `{requirement}`, but this runtime is {version}"),
        )),
        _ => Ok(()),
    }
}

fn object(fields: &[(&str, JsValue)]) -> Object {
    let object = Object::new();
    for (key, value) in fields {
        Reflect::set(&object, &(*key).into(), value).expect("a new object takes any field");
    }
    object
}
