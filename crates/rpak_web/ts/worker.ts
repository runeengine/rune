// Prepares an rpak, in a worker: only there can OPFS be written to at once in every browser,
// and compiling does not stop the page.
//
// OPFS, of the page's origin:
//
//   rune/rpaks/<sha256 of the rpak>/...       its files, laid out as in the archive
//   rune/compiled/<jco>  /<content hash>      each mod, compiled by this build of jco

import type * as Compiler from "compiler";
import type { Build } from "./pkg/build.js";
import type { Request, Response } from "./messages.js";
import type { Prepared } from "./prepared.js";
import initRpak, { open, type Config, type Project } from "./rpak.js";

/** In every browser that has OPFS, but not in TypeScript's types. */
declare global {
  interface FileSystemFileHandle {
    move(name: string): Promise<void>;
  }
}

/** What is kept of an rpak besides its files. */
interface Info {
  /** What the files were checked for: the build, after `DEVELOPMENT` if they were for that. */
  checked: string;
  name: string;
  title: string;
  mods: { name: string; hash: string; config?: Config }[];
  scenes?: string;
  assets: string[];
}

/** What `pkg/build.js` says. The page passes it on, so that both use the same build. */
let build: Build;

/** What `checked` starts with in development. */
const DEVELOPMENT = "development";

/** Written last: a directory without it was left half written. */
const DONE = ".prepared.json";

self.onmessage = async ({ data }: MessageEvent<Request>) => {
  const { rpak, development } = data;
  build = data.build;
  let response: Response;
  try {
    response = { prepared: await prepare(rpak, development) };
  } catch (e) {
    response = { error: message(e) };
  }
  self.postMessage(response);
};

async function prepare(rpak: Blob, development: boolean): Promise<Prepared> {
  const version = development ? undefined : build.rune;
  // What the files were checked for.
  const checked = development ? `${DEVELOPMENT} ${build.id}` : build.id;
  const archive = new Uint8Array(await rpak.arrayBuffer());
  const id = hex(await crypto.subtle.digest("SHA-256", archive));
  const root = await (
    await navigator.storage.getDirectory()
  ).getDirectoryHandle("rune", { create: true });
  // Two tabs preparing the same files would fail on each other's open ones.
  return navigator.locks.request("rune-prepare", async () => {
    const rpaks = await directory(root, ["rpaks"]);
    const compiled = await directory(root, ["compiled", build.jco]);

    let info = await readInfo(rpaks, id);
    const cached = { files: info !== undefined, mods: 0 };
    let project: Project | undefined;
    // The checks depend on the version, so files kept by another build are checked again.
    if (info?.checked !== checked) {
      project = await openRpak(archive, version);
      info = await unpack(rpaks, id, project, checked);
      if (development) await removeOthers(rpaks, id, info.name);
    }

    const mods: Prepared["mods"] = [];
    const configs: Prepared["configs"] = [];
    for (const { name, hash, config } of info.mods) {
      let file = await readFile(compiled, [hash]);
      if (file) {
        cached.mods += 1;
      } else {
        project ??= await openRpak(archive, version);
        const { component } = project.mods.find((module) => module.hash === hash)!;
        await writeFile(compiled, [hash], await compile(name, component));
        file = await keptFile(compiled, [hash]);
      }
      mods.push([name, file]);
      if (config) configs.push([name, config.mod, config.json]);
    }

    const dir = await rpaks.getDirectoryHandle(id);
    const assets: Prepared["assets"] = [];
    for (const path of info.assets) {
      assets.push([path, await keptFile(dir, ["assets", ...path.split("/")])]);
    }
    return { title: info.title, assets, mods, configs, scenes: info.scenes, cached };
  });
}

async function openRpak(archive: Uint8Array, version: string | undefined): Promise<Project> {
  await initRpak();
  return open(archive, version);
}

/** Removes what else is kept of the project `name` in development: it was changed since. */
async function removeOthers(
  rpaks: FileSystemDirectoryHandle,
  id: string,
  name: string,
): Promise<void> {
  const others: string[] = [];
  for await (const other of rpaks.keys()) if (other !== id) others.push(other);
  for (const other of others) {
    const info = await readInfo(rpaks, other);
    if (info?.name === name && info.checked.startsWith(DEVELOPMENT)) {
      await rpaks.removeEntry(other, { recursive: true });
    }
  }
}

async function unpack(
  rpaks: FileSystemDirectoryHandle,
  id: string,
  project: Project,
  checked: string,
): Promise<Info> {
  await rpaks.removeEntry(id, { recursive: true }).catch(ignoreMissing);
  const dir = await rpaks.getDirectoryHandle(id, { create: true });
  for (const { path, data } of project.files) await writeFile(dir, path.split("/"), data);
  const info: Info = {
    checked,
    name: project.name,
    title: project.title,
    mods: project.mods.map(({ name, hash, config }) => ({ name, hash, config })),
    scenes: project.scenes,
    assets: project.files
      .filter(({ path }) => path.startsWith("assets/"))
      .map(({ path }) => path.slice("assets/".length)),
  };
  await writeFile(dir, [DONE], new TextEncoder().encode(JSON.stringify(info)));
  return info;
}

async function readInfo(rpaks: FileSystemDirectoryHandle, id: string): Promise<Info | undefined> {
  const file = await readFile(rpaks, [id, DONE]);
  return file && JSON.parse(await file.text());
}

/** Loads the compiler only when there is something to compile: it is large. */
async function compile(name: string, component: Uint8Array): Promise<Uint8Array> {
  const { default: init, compile }: typeof Compiler = await import(`../${build.compiler}/compiler.js`);
  await init();
  try {
    return compile(component);
  } catch (e) {
    throw new Error(`mod \`${name}\` cannot be compiled: ${message(e)}`);
  }
}

async function directory(
  from: FileSystemDirectoryHandle,
  path: string[],
): Promise<FileSystemDirectoryHandle> {
  for (const name of path) from = await from.getDirectoryHandle(name, { create: true });
  return from;
}

/** The file at `path` in `dir`, or undefined if there is none. */
async function readFile(dir: FileSystemDirectoryHandle, path: string[]): Promise<File | undefined> {
  try {
    for (const name of path.slice(0, -1)) dir = await dir.getDirectoryHandle(name);
    return await (await dir.getFileHandle(path.at(-1)!)).getFile();
  } catch (e) {
    ignoreMissing(e);
    return undefined;
  }
}

/** The file at `path` in `dir`, which has to be there. */
async function keptFile(dir: FileSystemDirectoryHandle, path: string[]): Promise<File> {
  const file = await readFile(dir, path);
  if (!file) throw new Error(`${path.join("/")} is missing from what was kept of the rpak`);
  return file;
}

/**
 * Written under another name, then renamed: a file is there whole or not at all, even if the page
 * is closed meanwhile. The runtime trusts compiled mods, and must never read half of one.
 */
async function writeFile(
  dir: FileSystemDirectoryHandle,
  path: string[],
  data: Uint8Array,
): Promise<void> {
  dir = await directory(dir, path.slice(0, -1));
  const file = await dir.getFileHandle(`${path.at(-1)}.partial`, { create: true });
  const access = await file.createSyncAccessHandle();
  try {
    access.truncate(0);
    let written = 0;
    while (written < data.length) {
      written += access.write(data.subarray(written) as Uint8Array<ArrayBuffer>, { at: written });
    }
    access.flush();
  } finally {
    access.close();
  }
  await file.move(path.at(-1)!);
}

function ignoreMissing(e: unknown): void {
  if (!(e instanceof DOMException && e.name === "NotFoundError")) throw e;
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

function hex(buffer: ArrayBuffer): string {
  return Array.from(new Uint8Array(buffer), (b) => b.toString(16).padStart(2, "0")).join("");
}
