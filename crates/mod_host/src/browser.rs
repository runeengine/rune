//! Runs mods with the engine of the browser: `runeengine_mod_compiler` turns a mod into JavaScript and core
//! wasm with jco, and `ts/host.ts` runs that and gives it the interface, for which it calls [`Host`].

use crate::assets::{Kind, State};
use crate::event::Event;
use crate::system::{Declaration, Param};
use crate::world;
use anyhow::{Result, anyhow};
use bevy::ecs::entity::Entity;
use js_sys::{Array, Uint8Array};
use serde::Deserialize;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

/// `ts/host.ts`, which `cargo xtask-web bundle` builds to where it is next to the runtime.
#[wasm_bindgen(raw_module = "./mod_host/js/host.js")]
extern "C" {
    fn init(host: Host);

    #[wasm_bindgen(catch)]
    async fn load(packed: Uint8Array, config: &str) -> Result<JsValue, JsValue>;

    fn unload(id: u32);

    fn setup(id: u32) -> String;

    #[wasm_bindgen(catch)]
    fn run(id: u32, system: u32, params: &[u32]) -> Result<(), JsValue>;
}

pub struct Engine;

impl Engine {
    pub fn new() -> Self {
        init(Host);
        Self
    }

    /// Loads what `runeengine_mod_compiler` made of a mod. Anything else runs as part of the page. `config` is the
    /// JSON that the mod gets.
    pub async fn load(&self, bytes: &[u8], config: Arc<str>) -> Result<Module> {
        let id = load(Uint8Array::from(bytes), &config).await;
        let id = id.map_err(error)?;
        Ok(Module(id.as_f64().expect("`load` returns a number") as u32))
    }
}

/// A mod in `ts/host.ts`, by its id there.
pub struct Module(u32);

impl Drop for Module {
    fn drop(&mut self) {
        unload(self.0);
    }
}

/// What `setup` in `ts/host.ts` returns.
#[derive(Deserialize)]
struct Setup {
    systems: Vec<Declaration>,
    error: Option<String>,
}

impl Module {
    /// The systems the mod declared, up to where its `setup` failed if it did.
    pub fn setup(&self) -> (Vec<Declaration>, Result<()>) {
        let Setup { systems, error } =
            serde_json::from_str(&setup(self.0)).expect("`setup` returns this");
        (systems, error.map_or(Ok(()), |e| Err(anyhow!(e))))
    }

    /// Runs the system that the mod calls `system`, in a new instance of the mod.
    pub fn run(&self, system: u32, params: &[Param]) -> Result<()> {
        // For each what it is, and its index.
        let params: Vec<u32> = params
            .iter()
            .flat_map(|param| match param {
                Param::Commands => [0, 0],
                Param::Query(index) => [1, *index as u32],
                Param::Resource(index) => [2, *index as u32],
                Param::EventReader(index) => [3, *index as u32],
                Param::EventWriter(index) => [4, *index as u32],
            })
            .collect();
        run(self.0, system, &params).map_err(error)
    }
}

fn error(e: JsValue) -> anyhow::Error {
    match e.dyn_ref::<js_sys::Error>() {
        Some(e) => anyhow!("{}", String::from(e.message())),
        None => anyhow!("{e:?}"),
    }
}

fn js<T>(result: Result<T>) -> Result<T, JsError> {
    result.map_err(|e| JsError::new(&format!("{e:#}")))
}

/// [`world`], for `ts/host.ts`. Entities are passed as their bits, and queries and components as
/// their index.
#[wasm_bindgen]
pub struct Host;

#[wasm_bindgen]
impl Host {
    pub fn spawn(&self) -> Result<u64, JsError> {
        js(world::spawn().map(Entity::to_bits))
    }

    pub fn insert(&self, entity: u64, name: String, value: Vec<u8>) -> Result<(), JsError> {
        js(world::insert(Entity::from_bits(entity), name, value))
    }

    pub fn remove(&self, entity: u64, name: String) -> Result<(), JsError> {
        js(world::remove(Entity::from_bits(entity), name))
    }

    pub fn despawn(&self, entity: u64) -> Result<(), JsError> {
        js(world::despawn(Entity::from_bits(entity)))
    }

    pub fn try_despawn(&self, entity: u64) -> Result<(), JsError> {
        js(world::try_despawn(Entity::from_bits(entity)))
    }

    /// The entities that `query` matches.
    pub fn entities(&self, query: usize) -> Result<Vec<u64>, JsError> {
        let entities = js(world::entities(query))?;
        Ok(entities.into_iter().map(Entity::to_bits).collect())
    }

    pub fn matches(&self, query: usize, entity: u64) -> Result<bool, JsError> {
        js(world::matches(query, Entity::from_bits(entity)))
    }

    pub fn get(&self, query: usize, entity: u64, index: usize) -> Result<Vec<u8>, JsError> {
        js(world::get(query, Entity::from_bits(entity), index))
    }

    pub fn set(
        &self,
        query: usize,
        entity: u64,
        index: usize,
        value: Vec<u8>,
    ) -> Result<(), JsError> {
        js(world::set(query, Entity::from_bits(entity), index, value))
    }

    pub fn get_resource(&self, query: usize) -> Result<Option<Vec<u8>>, JsError> {
        js(world::get_resource(query))
    }

    pub fn set_resource(&self, query: usize, value: Vec<u8>) -> Result<(), JsError> {
        js(world::set_resource(query, value))
    }

    pub fn insert_resource(&self, name: String, value: Vec<u8>) -> Result<(), JsError> {
        js(world::insert_resource(name, value))
    }

    pub fn remove_resource(&self, name: String) -> Result<(), JsError> {
        js(world::remove_resource(name))
    }

    /// For each event its entity, or `undefined`, and its value.
    pub fn read_events(&self, query: usize) -> Result<Vec<Array>, JsError> {
        let events = js(world::read_events(query))?;
        let pair = |event: Event| {
            let entity = event.entity.map(Entity::to_bits);
            Array::of2(&entity.into(), &Uint8Array::from(&event.value[..]))
        };
        Ok(events.into_iter().map(pair).collect())
    }

    pub fn write_event(
        &self,
        query: usize,
        entity: Option<u64>,
        value: Vec<u8>,
    ) -> Result<(), JsError> {
        js(world::write_event(
            query,
            entity.map(Entity::from_bits),
            value,
        ))
    }

    /// Its state, and if that is `failed`, why.
    pub fn load_asset(&self, path: String, kind: &str) -> Result<Vec<String>, JsError> {
        Ok(match js(world::load_asset(path, js(asset_kind(kind))?))? {
            State::Loading => vec!["loading".to_owned()],
            State::Loaded => vec!["loaded".to_owned()],
            State::Failed(error) => vec!["failed".to_owned(), error],
        })
    }

    pub fn unload_asset(&self, path: String, kind: &str) -> Result<(), JsError> {
        js(world::unload_asset(path, js(asset_kind(kind))?))
    }

    pub fn read_asset(&self, path: String) -> Result<Option<Vec<u8>>, JsError> {
        js(world::read_asset(path))
    }
}

fn asset_kind(kind: &str) -> Result<Kind> {
    match kind {
        "image" => Ok(Kind::Image),
        "file" => Ok(Kind::File),
        _ => Err(anyhow!("there is no kind `{kind}` of assets")),
    }
}
