// Runs the built prototype in Chromium: node test.mjs [prefix of screenshots]
// Needs Playwright, and ./build.sh to have been run.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { gunzipSync, gzipSync } from "node:zlib";
import { pack } from "./bench/pack.mjs";
import { serve } from "./serve.mjs";

const { chromium } = createRequire(import.meta.url)("playwright");
const note = readFileSync(new URL("demo/hello_web/assets/note.txt", import.meta.url), "utf8");
const server = await serve(0);
const url = `http://localhost:${server.address().port}/`;
const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 800, height: 600 } });

/** Opens a page and records what it logs. */
async function open(path) {
  const page = await context.newPage();
  const log = [];
  page.on("console", (message) => log.push(message.text()));
  page.on("pageerror", (error) => log.push(`uncaught: ${error.message}`));
  await page.goto(url + path);
  return { page, log };
}

async function waitFor(what, check, log) {
  for (let i = 0; i < 300; i++) {
    if (await check()) return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`timed out waiting for ${what}\n${log.join("\n")}`);
}

async function runs(backend) {
  const { page, log } = await open(`?rpak=hello_web.rpak&backend=${backend}`);
  await waitFor("the mod", () => log.some((l) => l.includes("Hello from spinner!")), log);
  // The mod turns its text, so the picture has to keep changing.
  const shot = () => page.screenshot({ clip: { x: 0, y: 0, width: 800, height: 500 } });
  let before = await shot();
  let changes = 0;
  await waitFor("the picture to move", async () => {
    const after = await shot();
    changes = before.equals(after) ? 0 : changes + 1;
    before = after;
    return changes >= 3;
  }, log);
  const bad = log.filter((l) => /uncaught|panicked|ERROR/.test(l));
  assert.deepEqual(bad, []);
  // `ready` comes after the mod, when the page gets to it.
  await waitFor("the page", () => page.evaluate(() => window.prepared !== undefined), log);
  const prepared = await page.evaluate(async () => {
    const { cached, seconds, assets } = window.prepared;
    const texts = assets.map(async ([path, file]) => [path, await file.text()]);
    return { cached, seconds, assets: await Promise.all(texts) };
  });
  assert.deepEqual(prepared.assets, [["note.txt", note]]);
  return { page, prepared };
}

async function fails(backend, rpak, expected) {
  const { page, log } = await open(`?backend=${backend}`);
  await page.setInputFiles("input", { name: "x.rpak", mimeType: "", buffer: rpak });
  const text = () => page.textContent("#message");
  await waitFor("an error", async () => (await text()).startsWith("error"), log);
  assert.match(await text(), expected);
  await page.close();
}

/** Runs a mod that uses most of the interface, and says what it finds. */
async function interfaceWorks(backend, rpak) {
  const { page, log } = await open(`?backend=${backend}`);
  await page.setInputFiles("input", rpak);
  await waitFor("the mod", () => log.some((l) => l.includes("interface: found")), log);
  // It would find more in the next frames if something was not removed.
  await page.waitForTimeout(500);
  const said = log.flatMap((l) => l.match(/interface: \w+( \d+)?/)?.[0] ?? []);
  assert.deepEqual(said, ["interface: changed", "interface: found 2"], log.join("\n"));
  assert.deepEqual(log.filter((l) => /uncaught|panicked|ERROR/.test(l)), []);
  await page.close();
}

/** `archive` with `from` replaced by `to`, of the same length, in the file at `path`. */
function edited(archive, path, from, to) {
  assert.equal(from.length, to.length);
  const tar = gunzipSync(archive);
  const start = tar.indexOf(path);
  const at = tar.indexOf(from, start);
  assert.ok(start >= 0 && at >= 0);
  tar.write(to, at, "latin1");
  return gzipSync(tar);
}

const interfaceRpak = pack("interface");
try {
  for (const backend of ["jco", "pulley"]) {
    // Its files are kept for both backends, but the first of them has nothing of either.
    const first = await runs(backend);
    assert.deepEqual(first.prepared.cached, { files: backend !== "jco", mods: 0 });
    console.log(`${backend}, first run: ready in ${first.prepared.seconds} s`);
    if (process.argv[2]) await first.page.screenshot({ path: `${process.argv[2]}-${backend}.png` });
    await first.page.close();

    const second = await runs(backend);
    assert.deepEqual(second.prepared.cached, { files: true, mods: 1 });
    console.log(`${backend}, second run: ready in ${second.prepared.seconds} s, from OPFS`);
    await second.page.close();

    await interfaceWorks(backend, interfaceRpak);
    console.log(`${backend}, interface: works`);

    const rpak = readFileSync(new URL("www/hello_web.rpak", import.meta.url));
    await fails(backend, Buffer.from("not an rpak"), /invalid rpak archive/);
    await fails(
      backend,
      edited(rpak, "rune.toml", 'rune = "0.0.3"', 'rune = "0.0.2"'),
      /needs Rune `\^0\.0\.2`, but this runtime is 0\.0\.3/,
    );
    // Only what the compiler here made may reach the runtime, never compiled code from an rpak.
    await fails(
      backend,
      edited(rpak, "mods/spinner/spinner.wasm", "\0asm", "\x7fELF"),
      /mod `spinner` cannot be compiled/,
    );
    console.log(`${backend}, bad rpaks: refused`);
  }
  await fails("other", Buffer.from(""), /there is no backend `other`/);
} finally {
  await browser.close();
  server.close();
}
