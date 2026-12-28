// Runs the mods that ../../compiler compiled, for the runtime: ../src has the other half, `host`.
//
// The classes are the resources of the wasvy:ecs/app interface. A mod only gets handles of
// them, so it cannot make up an entity or a query.

import { flush, wasi } from "./wasi.js";

/** `Host` in ../src/host.rs. */
let host;
/** The systems the mod declares, while its `setup` runs. */
let declared;
/** Compiled mods by id: `{ instantiate, modules }`. */
const mods = new Map();
let nextId = 0;

export function init(runtime) {
  host = runtime;
}

/** Loads what `compile` in ../../compiler gave, and returns its id. */
export async function load(packed) {
  const files = unpack(packed);
  const js = URL.createObjectURL(new Blob([files.get("mod.js")], { type: "text/javascript" }));
  files.delete("mod.js");
  try {
    const { instantiate } = await import(js);
    const modules = new Map();
    for (const [name, wasm] of files) modules.set(name, await WebAssembly.compile(wasm));
    mods.set(nextId, { instantiate, modules });
    return nextId++;
  } finally {
    URL.revokeObjectURL(js);
  }
}

export function unload(id) {
  mods.delete(id);
}

/** Runs the mod's `setup`. Returns the systems it declared, even if it failed, as JSON. */
export function setup(id) {
  declared = [];
  let error = null;
  try {
    instance(id).setup(new App());
  } catch (e) {
    error = message(e);
  } finally {
    flush();
  }
  const systems = declared;
  declared = undefined;
  return JSON.stringify({ systems, error });
}

/** Runs a system in a new instance of the mod, as wasvy does. `params`: a query, or -1 for commands. */
export function run(id, system, params) {
  const name = exportName(system);
  const exports = instance(id);
  if (!Object.hasOwn(exports, name) || name.startsWith("_")) {
    throw new Error(`Missing ${system} function`);
  }
  try {
    exports[name](...Array.from(params, (id) => (id < 0 ? new Commands() : new Query(id))));
  } catch (e) {
    throw new Error(message(e));
  } finally {
    flush();
  }
}

function instance(id) {
  const { instantiate, modules } = mods.get(id);
  return instantiate(
    (name) => modules.get(name),
    imports,
    (module, imports) => new WebAssembly.Instance(module, imports),
  );
}

/**
 * The name jco gives the export `name`: `my-system` is `mySystem`. The compiler makes names
 * lowercase before jco gets them, so `my-HTTP-system` is `myHttpSystem`.
 */
function exportName(name) {
  return name.toLowerCase().replace(/-(.)/g, (_, letter) => letter.toUpperCase());
}

function message(e) {
  return e?.stack ?? String(e);
}

function unpack(packed) {
  const length = new DataView(packed.buffer, packed.byteOffset).getUint32(0, true);
  let at = 4 + length;
  const index = JSON.parse(new TextDecoder().decode(packed.subarray(4, at)));
  return new Map(index.map(([name, size]) => [name, packed.subarray(at, (at += size))]));
}

function declaring() {
  if (declared === undefined) throw new Error("Systems can only be modified in a setup function");
  return declared;
}

class App {
  addSystems(schedule, systems) {
    declaring();
    for (const system of systems) system.declaration.schedules.push(schedule);
  }
}

class System {
  constructor(name) {
    const systems = declaring();
    this.id = systems.length;
    this.declaration = { name, params: [], schedules: [], before: [], after: [] };
    systems.push(this.declaration);
  }
  addCommands() {
    this.declaration.params.push(null);
  }
  addQuery(items) {
    this.declaration.params.push(items);
  }
  before(other) {
    this.declaration.before.push(other.id);
  }
  after(other) {
    this.declaration.after.push(other.id);
  }
}

class Entity {
  constructor(entity) {
    this.entity = entity;
  }
}

class Commands {
  spawnEmpty() {
    return new EntityCommands(host.spawn());
  }
  spawn(bundle) {
    const commands = this.spawnEmpty();
    commands.insert(bundle);
    return commands;
  }
  entity({ entity }) {
    return new EntityCommands(entity);
  }
}

class EntityCommands {
  constructor(entity) {
    this.entity = entity;
  }
  id() {
    return new Entity(this.entity);
  }
  insert(bundle) {
    for (const [type, value] of bundle) host.insert(this.entity, type, value);
  }
  remove(types) {
    for (const type of types) host.remove(this.entity, type);
  }
  despawn() {
    host.despawn(this.entity);
  }
  tryDespawn() {
    host.try_despawn(this.entity);
  }
}

class Query {
  constructor(id) {
    this.id = id;
    this.next = 0;
  }
  iter() {
    // All at once: what a query matches cannot change while the system runs.
    this.entities ??= host.entities(this.id);
    if (this.next >= this.entities.length) return undefined;
    return new QueryResult(this.id, this.entities[this.next++]);
  }
}

class QueryResult {
  constructor(query, entity) {
    this.query = query;
    this.id = entity;
  }
  entity() {
    return new Entity(this.id);
  }
  component(index) {
    return new Component(this.query, this.id, index);
  }
}

class Component {
  constructor(query, entity, index) {
    this.query = query;
    this.entity = entity;
    this.index = index;
  }
  get() {
    return host.get(this.query, this.entity, this.index);
  }
  set(value) {
    host.set(this.query, this.entity, this.index, value);
  }
  invoke(method, params) {
    return host.invoke(this.query, this.entity, this.index, method, params);
  }
}

class Serialize {
  getType() {
    return host.codec();
  }
}

const interfaces = {
  ...wasi,
  "wasvy:ecs/app": {
    App,
    Commands,
    Component,
    Entity,
    EntityCommands,
    Query,
    QueryResult,
    Serialize,
    System,
  },
};

/** What mods import. One that needs anything else cannot run, as natively. */
const imports = new Proxy(interfaces, {
  get(interfaces, name) {
    if (Object.hasOwn(interfaces, name)) return interfaces[name];
    throw new Error(`mods cannot import ${String(name)} here`);
  },
});
