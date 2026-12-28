// Prepares an rpak, in a worker: only there can OPFS be written to at once in every browser,
// and compiling does not stop the page.
//
// OPFS, of the page's origin:
//
//   rune/rpaks/<sha256 of the rpak>/...       its files, laid out as in the archive
//   rune/compiled/<jco>  /<content hash>      each mod, compiled by this build of jco

import initFront, { open } from "./front.js";

/** What `www/pkg/build.js` says. The page passes it on, so that both use the same build. */
let build;

/** Written last: a directory without it was left half written. */
const DONE = ".prepared.json";

self.onmessage = async ({ data }) => {
  const { rpak, development } = data;
  build = data.build;
  try {
    self.postMessage({ prepared: await prepare(rpak, development) });
  } catch (e) {
    self.postMessage({ error: e?.message ?? String(e) });
  }
};

async function prepare(rpak, development) {
  const version = development ? undefined : build.rune;
  // What the files were checked for.
  const checked = development ? "development" : build.id;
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
    let project;
    // The checks depend on the version, so files kept by another build are checked again.
    if (info?.checked !== checked) {
      project = await openRpak(archive, version);
      info = await unpack(rpaks, id, project, checked);
      if (development) await removeOthers(rpaks, id, info);
    }

    const mods = [];
    for (const { name, hash } of info.mods) {
      let file = await readFile(compiled, [hash]);
      if (file) {
        cached.mods += 1;
      } else {
        project ??= await openRpak(archive, version);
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

async function openRpak(archive, version) {
  await initFront();
  return open(archive, version);
}

/** Removes what else is kept of the project in development `info` is of: it was changed since. */
async function removeOthers(rpaks, id, { name, checked }) {
  const others = [];
  for await (const other of rpaks.keys()) if (other !== id) others.push(other);
  for (const other of others) {
    const info = await readInfo(rpaks, other);
    if (info?.name === name && info.checked === checked) {
      await rpaks.removeEntry(other, { recursive: true });
    }
  }
}

async function unpack(rpaks, id, project, checked) {
  await rpaks.removeEntry(id, { recursive: true }).catch(ignoreMissing);
  const dir = await rpaks.getDirectoryHandle(id, { create: true });
  for (const { path, data } of project.files) await writeFile(dir, path.split("/"), data);
  const info = {
    checked,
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
  const { default: init, compile } = await import(`../${build.compiler}/compiler.js`);
  await init();
  try {
    return compile(component);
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
