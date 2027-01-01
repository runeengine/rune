// Apart from `messages.ts`, for sites: `cargo xtask-web bundle` puts the types of this in `pkg`.

/** What the runtime needs to start an rpak. */
export interface Prepared {
  /** What the project is called, for people to read. */
  title: string;
  /** By their path in the assets directory. */
  assets: [path: string, file: File][];
  /** Compiled, in the order they are loaded. */
  mods: [name: string, file: File][];
  /** Of the mods that take one: what the project calls the mod, the mod's own name, and JSON. */
  configs: [name: string, mod: string, json: string][];
  /** All scenes, in JSON, if the project has any. */
  scenes?: string;
  /** What was there from an earlier run: the files of the rpak, and how many compiled mods. */
  cached: { files: boolean; mods: number };
}
