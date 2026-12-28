// Prepares an rpak, in a worker: only there can OPFS be written to at once in every browser,
// and compiling does not stop the page.
//
// OPFS, of the page's origin:
//
//   rune/rpaks/<sha256 of the rpak>/...       its files, laid out as in the archive
//   rune/compiled/<build>/<content hash>      each mod, compiled for this build of the runtime

import initFront, { open } from "./pkg/front.js";
import build from "./pkg/build.js";

/** Written last: a directory without it was left half written. */
const DONE = ".prepared.json";

self.onmessage = async ({ data: rpak }) => {
  try {
    self.postMessage({ prepared: await prepare(rpak) });
  } catch (e) {
    self.postMessage({ error: e?.message ?? String(e) });
  }
};

async function prepare(rpak) {
  const archive = new Uint8Array(await rpak.arrayBuffer());
  const id = hex(await crypto.subtle.digest("SHA-256", archive));
  const root = await (
    await navigator.storage.getDirectory()
  ).getDirectoryHandle("rune", { create: true });
  // Two tabs preparing the same files would fail on each other's open ones.
  return navigator.locks.request("rune-prepare", async () => {
    const rpaks = await directory(root, ["rpaks"]);
    const compiled = await directory(root, ["compiled", build.id]);

    let info = await readInfo(rpaks, id);
    const cached = { files: info !== undefined, mods: 0 };
    let project;
    // The checks depend on the runtime, so files kept by another build are checked again.
    if (info?.build !== build.id) {
      project = await openRpak(archive);
      info = await unpack(rpaks, id, project);
    }

    const mods = [];
    for (const { name, hash } of info.mods) {
      let file = await readFile(compiled, [hash]);
      if (file) {
        cached.mods += 1;
      } else {
        project ??= await openRpak(archive);
        const { component } = project.mods.find((module) => module.hash === hash);
        await writeFile(compiled, [hash], await compile(name, component));
        file = await readFile(compiled, [hash]);
      }
      mods.push([name, file]);
    }

    const dir = await rpaks.getDirectoryHandle(id);
    const assets = [];
    for (const path of info.assets) {
      assets.push([path, await readFile(dir, ["assets", ...path.split("/")])]);
    }
    return { name: info.name, assets, mods, cached };
  });
}

async function openRpak(archive) {
  await initFront();
  return open(archive, build.rune);
}

async function unpack(rpaks, id, project) {
  await rpaks.removeEntry(id, { recursive: true }).catch(ignoreMissing);
  const dir = await rpaks.getDirectoryHandle(id, { create: true });
  for (const { path, data } of project.files) await writeFile(dir, path.split("/"), data);
  const info = {
    build: build.id,
    name: project.name,
    mods: project.mods.map(({ name, hash }) => ({ name, hash })),
    assets: project.files
      .filter(({ path }) => path.startsWith("assets/"))
      .map(({ path }) => path.slice("assets/".length)),
  };
  await writeFile(dir, [DONE], new TextEncoder().encode(JSON.stringify(info)));
  return info;
}

async function readInfo(rpaks, id) {
  const file = await readFile(rpaks, [id, DONE]);
  return file && JSON.parse(await file.text());
}

/** Loads the compiler only when there is something to compile: it is large. */
async function compile(name, component) {
  const compiler = await import("./pkg/compiler.js");
  await compiler.default();
  try {
    return compiler.compile(component);
  } catch (e) {
    throw new Error(`mod \`${name}\` cannot be compiled: ${e?.message ?? e}`);
  }
}

async function directory(from, path) {
  for (const name of path) from = await from.getDirectoryHandle(name, { create: true });
  return from;
}

/** The file at `path` in `dir`, or undefined if there is none. */
async function readFile(dir, path) {
  try {
    for (const name of path.slice(0, -1)) dir = await dir.getDirectoryHandle(name);
    return await (await dir.getFileHandle(path.at(-1))).getFile();
  } catch (e) {
    ignoreMissing(e);
  }
}

/**
 * Written under another name, then renamed: a file is there whole or not at all, even if the page
 * is closed meanwhile. The runtime trusts compiled mods, and must never read half of one.
 */
async function writeFile(dir, path, data) {
  dir = await directory(dir, path.slice(0, -1));
  const file = await dir.getFileHandle(`${path.at(-1)}.partial`, { create: true });
  const access = await file.createSyncAccessHandle();
  try {
    access.truncate(0);
    let written = 0;
    while (written < data.length) {
      written += access.write(data.subarray(written), { at: written });
    }
    access.flush();
  } finally {
    access.close();
  }
  await file.move(path.at(-1));
}

function ignoreMissing(e) {
  if (e?.name !== "NotFoundError") throw e;
}

function hex(buffer) {
  return Array.from(new Uint8Array(buffer), (b) => b.toString(16).padStart(2, "0")).join("");
}
