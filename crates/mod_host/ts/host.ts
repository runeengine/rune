// Runs the mods that ../../mod_compiler compiled, for the runtime: ../src/browser.rs has the other
// half.
//
// The classes are the resources of the rmod:api interfaces. A mod only gets handles of
// them, so it cannot make up an entity or a query.

import type { Host } from "runtime";
import { flush, wasi } from "./wasi.js";

/** What jco makes of a mod: `mod.js` exports it. */
type Instantiate = (
  getCoreModule: (name: string) => WebAssembly.Module,
  imports: object,
  instantiateCore: (
    module: WebAssembly.Module,
    imports: WebAssembly.Imports,
  ) => WebAssembly.Instance,
) => Exports;

/** What a mod exports. */
interface Exports {
  setup(app: App): void;
  run(system: number, params: Param[]): void;
}

type Param =
  | { tag: "commands"; val: Commands }
  | { tag: "query"; val: Query }
  | { tag: "resource"; val: Res }
  | { tag: "event-reader"; val: EventReader }
  | { tag: "event-writer"; val: EventWriter };

interface Mod {
  instantiate: Instantiate;
  modules: Map<string, WebAssembly.Module>;
  /** JSON in UTF-8. */
  config: Uint8Array;
}

/** The `query-for` of the interface. */
type QueryFor = { tag: "ref" | "mut" | "with" | "without"; val: string };
/** Its `resource-for`. */
type ResourceFor = { tag: "ref" | "mut"; val: string };
/** `ParamFor` in ../src/system.rs. */
type ParamFor =
  | { tag: "commands" }
  | { tag: "query"; val: QueryFor[] }
  | { tag: "resource"; val: ResourceFor }
  | { tag: "event-reader" | "event-writer"; val: string };
/** Its `components`, by name. */
type Components = [name: string, value: Uint8Array][];

/** `Declaration` in ../src/system.rs. */
interface Declaration {
  id: number;
  name: string;
  params: ParamFor[];
  schedules: string[];
  before: number[];
  after: number[];
}

/** `Host` in ../src/browser.rs. */
let host: Host;
/** The systems the mod declares, while its `setup` runs. */
let declared: Declaration[] | undefined;
/** The mod of which something runs. */
let running: Mod | undefined;
/** Compiled mods by id. */
const mods = new Map<number, Mod>();
let nextId = 0;

export function init(runtime: Host): void {
  host = runtime;
}

/** Loads what `compile` in ../../mod_compiler gave, and returns its id. `json` is its config. */
export async function load(packed: Uint8Array<ArrayBuffer>, json: string): Promise<number> {
  const files = unpack(packed);
  const js = URL.createObjectURL(new Blob([files.get("mod.js")!], { type: "text/javascript" }));
  files.delete("mod.js");
  try {
    const { instantiate }: { instantiate: Instantiate } = await import(js);
    const modules = new Map<string, WebAssembly.Module>();
    for (const [name, wasm] of files) modules.set(name, await WebAssembly.compile(wasm));
    mods.set(nextId, { instantiate, modules, config: new TextEncoder().encode(json) });
    return nextId++;
  } finally {
    URL.revokeObjectURL(js);
  }
}

export function unload(id: number): void {
  mods.delete(id);
}

/** Runs the mod's `setup`. Returns the systems it declared, even if it failed, as JSON. */
export function setup(id: number): string {
  const systems: Declaration[] = [];
  declared = systems;
  let error: string | null = null;
  try {
    instance(id).setup(new App());
  } catch (e) {
    error = message(e);
  } finally {
    flush();
  }
  declared = undefined;
  running = undefined;
  return JSON.stringify({ systems, error });
}

/** Runs the system that the mod calls `system`, in a new instance. `params`: for each its kind, and an index. */
export function run(id: number, system: number, params: Uint32Array): void {
  const given: Param[] = [];
  for (let i = 0; i < params.length; i += 2) given.push(param(params[i], params[i + 1]));
  try {
    instance(id).run(system, given);
  } catch (e) {
    throw new Error(message(e));
  } finally {
    flush();
    running = undefined;
  }
}

function param(kind: number, index: number): Param {
  switch (kind) {
    case 0:
      return { tag: "commands", val: new Commands() };
    case 1:
      return { tag: "query", val: new Query(index) };
    case 2:
      return { tag: "resource", val: new Res(index) };
    case 3:
      return { tag: "event-reader", val: new EventReader(index) };
    case 4:
      return { tag: "event-writer", val: new EventWriter(index) };
    default:
      throw new Error(`there is no param of the kind ${kind}`);
  }
}

function instance(id: number): Exports {
  running = mods.get(id)!;
  const { instantiate, modules } = running;
  return instantiate(
    (name) => modules.get(name)!,
    imports,
    (module, imports) => new WebAssembly.Instance(module, imports),
  );
}

function message(e: unknown): string {
  return (e instanceof Error && e.stack) || String(e);
}

function unpack(packed: Uint8Array<ArrayBuffer>): Map<string, Uint8Array<ArrayBuffer>> {
  const length = new DataView(packed.buffer, packed.byteOffset).getUint32(0, true);
  let at = 4 + length;
  const index: [name: string, size: number][] = JSON.parse(new TextDecoder().decode(packed.subarray(4, at)));
  return new Map(index.map(([name, size]) => [name, packed.subarray(at, (at += size))]));
}

function declaring(): Declaration[] {
  if (declared === undefined) throw new Error("systems can only be declared in `setup`");
  return declared;
}

class App {
  addSystems(schedule: string, systems: System[]): void {
    declaring();
    for (const system of systems) system.declaration.schedules.push(schedule);
  }
}

class System {
  /** Its place among those declared. */
  readonly index: number;
  readonly declaration: Declaration;

  constructor(id: number, name: string) {
    const systems = declaring();
    this.index = systems.length;
    this.declaration = { id, name, params: [], schedules: [], before: [], after: [] };
    systems.push(this.declaration);
  }
  addCommands(): void {
    this.declaration.params.push({ tag: "commands" });
  }
  addQuery(items: QueryFor[]): void {
    this.declaration.params.push({ tag: "query", val: items });
  }
  addResource(access: ResourceFor): void {
    this.declaration.params.push({ tag: "resource", val: access });
  }
  addEventReader(event: string): void {
    this.declaration.params.push({ tag: "event-reader", val: event });
  }
  addEventWriter(event: string): void {
    this.declaration.params.push({ tag: "event-writer", val: event });
  }
  before(other: System): void {
    this.declaration.before.push(other.index);
  }
  after(other: System): void {
    this.declaration.after.push(other.index);
  }
}

class Entity {
  readonly entity: bigint;

  constructor(entity: bigint) {
    this.entity = entity;
  }
}

class Commands {
  spawnEmpty(): EntityCommands {
    return new EntityCommands(host.spawn());
  }
  spawn(components: Components): EntityCommands {
    const commands = this.spawnEmpty();
    commands.insert(components);
    return commands;
  }
  entity({ entity }: Entity): EntityCommands {
    return new EntityCommands(entity);
  }
  insertResource(name: string, value: Uint8Array): void {
    host.insert_resource(name, value);
  }
  removeResource(name: string): void {
    host.remove_resource(name);
  }
}

class EntityCommands {
  private readonly entity: bigint;

  constructor(entity: bigint) {
    this.entity = entity;
  }
  id(): Entity {
    return new Entity(this.entity);
  }
  insert(components: Components): void {
    for (const [name, value] of components) host.insert(this.entity, name, value);
  }
  remove(names: string[]): void {
    for (const name of names) host.remove(this.entity, name);
  }
  despawn(): void {
    host.despawn(this.entity);
  }
  tryDespawn(): void {
    host.try_despawn(this.entity);
  }
}

class Query {
  private readonly id: number;
  private entities: BigUint64Array | undefined;
  private next = 0;

  constructor(id: number) {
    this.id = id;
  }
  iter(): QueryResult | undefined {
    // All at once: what a query matches cannot change while the system runs.
    this.entities ??= host.entities(this.id);
    if (this.next >= this.entities.length) return undefined;
    return new QueryResult(this.id, this.entities[this.next++]);
  }
  get({ entity }: Entity): QueryResult | undefined {
    return host.matches(this.id, entity) ? new QueryResult(this.id, entity) : undefined;
  }
}

class Res {
  private readonly query: number;

  constructor(query: number) {
    this.query = query;
  }
  get(): Uint8Array | undefined {
    return host.get_resource(this.query);
  }
  set(value: Uint8Array): void {
    host.set_resource(this.query, value);
  }
}

/** The `event` of the interface. */
interface Event {
  entity: Entity | undefined;
  value: Uint8Array;
}

class EventReader {
  private readonly query: number;

  constructor(query: number) {
    this.query = query;
  }
  read(): Event[] {
    const events = host.read_events(this.query) as [entity: bigint | undefined, value: Uint8Array][];
    return events.map(([entity, value]) => ({
      entity: entity === undefined ? undefined : new Entity(entity),
      value,
    }));
  }
}

class EventWriter {
  private readonly query: number;

  constructor(query: number) {
    this.query = query;
  }
  write(entity: Entity | undefined, value: Uint8Array): void {
    host.write_event(this.query, entity?.entity, value);
  }
}

class QueryResult {
  private readonly query: number;
  private readonly id: bigint;

  constructor(query: number, entity: bigint) {
    this.query = query;
    this.id = entity;
  }
  entity(): Entity {
    return new Entity(this.id);
  }
  component(index: number): Component {
    return new Component(this.query, this.id, index);
  }
}

class Component {
  private readonly query: number;
  private readonly entity: bigint;
  private readonly index: number;

  constructor(query: number, entity: bigint, index: number) {
    this.query = query;
    this.entity = entity;
    this.index = index;
  }
  get(): Uint8Array {
    return host.get(this.query, this.entity, this.index);
  }
  set(value: Uint8Array): void {
    host.set(this.query, this.entity, this.index, value);
  }
}

type AssetKind = "image" | "file";
/** The `state` of the interface. */
type AssetState = { tag: "loading" } | { tag: "loaded" } | { tag: "failed"; val: string };

const assets = {
  load(path: string, kind: AssetKind): AssetState {
    const [tag, why] = host.load_asset(path, kind);
    return { tag, val: why } as AssetState;
  },
  unload(path: string, kind: AssetKind): void {
    host.unload_asset(path, kind);
  },
  read(path: string): Uint8Array | undefined {
    return host.read_asset(path);
  },
};

const interfaces: Record<string, object> = {
  ...wasi,
  "rmod:api/app": { App, System },
  "rmod:api/assets": assets,
  "rmod:api/config": { get: () => running!.config },
  "rmod:api/ecs": { Commands, Component, Entity, EntityCommands, Query, QueryResult, Res },
  "rmod:api/events": { EventReader, EventWriter },
};

/** What mods import. One that needs anything else cannot run, as natively. */
const imports = new Proxy(interfaces, {
  get(interfaces, name) {
    if (typeof name === "string" && Object.hasOwn(interfaces, name)) return interfaces[name];
    throw new Error(`mods cannot import ${String(name)} here`);
  },
});
