// Runs the mods that ../../wasvy_jco_compiler compiled, for the runtime: ../src/browser.rs has the other
// half.
//
// The classes are the resources of the wasvy:ecs/app interface. A mod only gets handles of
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

/** What a mod exports: `setup`, and its systems. */
type Exports = Record<string, (...params: (App | Commands | Query)[]) => void>;

interface Mod {
  instantiate: Instantiate;
  modules: Map<string, WebAssembly.Module>;
}

/** The `schedule` of wasvy's interface. */
type Schedule = { tag: string; val?: string };
/** Its `query-for`. */
type QueryFor = { tag: "ref" | "mut" | "with" | "without"; val: string };
/** Its `bundle`: components by the path of their type. */
type Bundle = [type: string, value: Uint8Array][];

/** `Declaration` in ../src/system.rs. */
interface Declaration {
  name: string;
  /** The items of a query, or `null` for commands. */
  params: (QueryFor[] | null)[];
  schedules: Schedule[];
  before: number[];
  after: number[];
}

/** `Host` in ../src/browser.rs. */
let host: Host;
/** The systems the mod declares, while its `setup` runs. */
let declared: Declaration[] | undefined;
/** Compiled mods by id. */
const mods = new Map<number, Mod>();
let nextId = 0;

export function init(runtime: Host): void {
  host = runtime;
}

/** Loads what `compile` in ../../wasvy_jco_compiler gave, and returns its id. */
export async function load(packed: Uint8Array<ArrayBuffer>): Promise<number> {
  const files = unpack(packed);
  const js = URL.createObjectURL(new Blob([files.get("mod.js")!], { type: "text/javascript" }));
  files.delete("mod.js");
  try {
    const { instantiate }: { instantiate: Instantiate } = await import(js);
    const modules = new Map<string, WebAssembly.Module>();
    for (const [name, wasm] of files) modules.set(name, await WebAssembly.compile(wasm));
    mods.set(nextId, { instantiate, modules });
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
  return JSON.stringify({ systems, error });
}

/** Runs a system in a new instance of the mod, as wasvy does. `params`: a query, or -1 for commands. */
export function run(id: number, system: string, params: Int32Array): void {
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

function instance(id: number): Exports {
  const { instantiate, modules } = mods.get(id)!;
  return instantiate(
    (name) => modules.get(name)!,
    imports,
    (module, imports) => new WebAssembly.Instance(module, imports),
  );
}

/**
 * The name jco gives the export `name`: `my-system` is `mySystem`. The compiler makes names
 * lowercase before jco gets them, so `my-HTTP-system` is `myHttpSystem`.
 */
function exportName(name: string): string {
  return name.toLowerCase().replace(/-(.)/g, (_, letter: string) => letter.toUpperCase());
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
  if (declared === undefined) throw new Error("Systems can only be modified in a setup function");
  return declared;
}

class App {
  addSystems(schedule: Schedule, systems: System[]): void {
    declaring();
    for (const system of systems) system.declaration.schedules.push(schedule);
  }
}

class System {
  readonly id: number;
  readonly declaration: Declaration;

  constructor(name: string) {
    const systems = declaring();
    this.id = systems.length;
    this.declaration = { name, params: [], schedules: [], before: [], after: [] };
    systems.push(this.declaration);
  }
  addCommands(): void {
    this.declaration.params.push(null);
  }
  addQuery(items: QueryFor[]): void {
    this.declaration.params.push(items);
  }
  before(other: System): void {
    this.declaration.before.push(other.id);
  }
  after(other: System): void {
    this.declaration.after.push(other.id);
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
  spawn(bundle: Bundle): EntityCommands {
    const commands = this.spawnEmpty();
    commands.insert(bundle);
    return commands;
  }
  entity({ entity }: Entity): EntityCommands {
    return new EntityCommands(entity);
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
  insert(bundle: Bundle): void {
    for (const [type, value] of bundle) host.insert(this.entity, type, value);
  }
  remove(types: string[]): void {
    for (const type of types) host.remove(this.entity, type);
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
  invoke(method: string, params: Uint8Array): Uint8Array {
    return host.invoke(this.query, this.entity, this.index, method, params);
  }
}

class Serialize {
  getType(): string {
    return host.codec();
  }
}

const interfaces: Record<string, object> = {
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
    if (typeof name === "string" && Object.hasOwn(interfaces, name)) return interfaces[name];
    throw new Error(`mods cannot import ${String(name)} here`);
  },
});
