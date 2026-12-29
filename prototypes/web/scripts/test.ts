// Runs the built prototype in Chromium: npm test -- [screenshot.png]
// Needs Playwright, and the prototype to be built.
import assert from "node:assert/strict";
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { request, type Server } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync, gzipSync } from "node:zlib";
import { chromium, type Page } from "playwright";
import { pack } from "./pack.ts";
import { portOf, serve } from "./serve.ts";
import build from "../target/www/pkg/build.js";

const note = readFileSync(new URL("../demo/hello_web/assets/note.txt", import.meta.url), "utf8");
const server = await serve(0);
const url = `http://localhost:${portOf(server)}/`;
/** Whether it was built with `--dist`. */
const compressed = existsSync(
  new URL(`../target/www/pkg/${build.runtime}/runtime_bg.wasm.br`, import.meta.url),
);
/** The paths browsers asked for. */
let asked: string[] = [];
server.on("request", (request) => asked.push(request.url!));
const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 800, height: 600 } });

/** A file to choose in a page. */
type Upload = { name: string; mimeType: string; buffer: Buffer };

/** Opens a page and records what it logs. */
async function open(path: string, base = url): Promise<{ page: Page; log: string[] }> {
  const page = await context.newPage();
  const log: string[] = [];
  page.on("console", (message) => log.push(message.text()));
  page.on("pageerror", (error) => log.push(`uncaught: ${error.message}`));
  await page.goto(new URL(path, base).href);
  return { page, log };
}

async function waitFor(
  what: string,
  check: () => unknown,
  log: string[],
): Promise<void> {
  for (let i = 0; i < 300; i++) {
    if (await check()) return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`timed out waiting for ${what}\n${log.join("\n")}`);
}

async function runs(path = "?rpak=hello_web.rpak", expected = note) {
  const { page, log } = await open(path);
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
    const { cached, seconds, assets } = window.prepared!;
    const texts = assets.map(async ([path, file]) => [path, await file.text()]);
    return { cached, seconds, assets: await Promise.all(texts) };
  });
  assert.deepEqual(prepared.assets, [["note.txt", expected]]);
  return { page, prepared };
}

async function fails(rpak: Buffer, expected: RegExp): Promise<void> {
  const { page, log } = await open("");
  await page.setInputFiles("input", { name: "x.rpak", mimeType: "", buffer: rpak });
  const text = async () => (await page.textContent("#message"))!;
  await waitFor("an error", async () => (await text()).startsWith("error"), log);
  assert.match(await text(), expected);
  await page.close();
}

/** Runs a mod that uses most of the interface, and says what it finds. */
async function interfaceWorks(rpak: string): Promise<void> {
  const { page, log } = await open("");
  await page.setInputFiles("input", rpak);
  await waitFor("the mod", () => log.some((l) => l.includes("interface: found")), log);
  // It would find more in the next frames if something was not removed.
  await page.waitForTimeout(500);
  const said = log.flatMap((l) => l.match(/interface: \w+( \d+)?/)?.[0] ?? []);
  assert.deepEqual(said, ["interface: changed", "interface: found 2"], log.join("\n"));
  assert.deepEqual(log.filter((l) => /uncaught|panicked|ERROR/.test(l)), []);
  await page.close();
}

/** Runs a mod that uses what the standard library needs WASI for. */
async function stdWorks(rpak: Upload): Promise<void> {
  const { page, log } = await open("");
  await page.setInputFiles("input", rpak);
  // Written without the end of a line, just before it exits.
  await waitFor("the mod", () => log.some((l) => l.includes("std: exits")), log);
  await waitFor("its exit", () => log.some((l) => l.includes("system `spawn` failed")), log);
  const said = log.flatMap((l) => l.match(/std: .*/)?.[0] ?? []);
  assert.deepEqual(said, [
    "std: in parts, \u3042",
    "std: to stderr",
    "std: args 0",
    "std: vars 0",
    "std: stdin Some(0)",
    "std: terminal false",
    "std: after 2026 true",
    "std: slept true",
    "std: map 2",
    ...["read", "write", "list", "tcp", "udp", "lookup"].map((what) => `std: ${what} true`),
    "std: exits",
  ]);
  await page.close();
}

/** Compares what the browser gets, compressed, with the files: those of `bundle --dist`. */
async function compressedFilesMatch(): Promise<void> {
  const names = [
    `${build.runtime}/runtime_bg.wasm`,
    `${build.runtime}/runtime.js`,
    `${build.compiler}/compiler_bg.wasm`,
    `${build.rpak}/rpak_bg.wasm`,
  ];
  const { page } = await open("");
  for (const name of names) {
    const file = readFileSync(new URL(`../target/www/pkg/${name}`, import.meta.url));
    const [encoding, hash] = await page.evaluate(async (name) => {
      const response = await fetch(`pkg/${name}`);
      const hash = await crypto.subtle.digest("SHA-256", await response.arrayBuffer());
      return [response.headers.get("content-encoding"), Array.from(new Uint8Array(hash))];
    }, name);
    assert.equal(encoding, "br", name);
    assert.deepEqual(Buffer.from(hash), createHash("sha256").update(file).digest(), name);
  }
  await page.close();
}

/** Runs a mod that imports what there is not. */
async function unknownImportFails(rpak: Buffer): Promise<void> {
  const { page, log } = await open("");
  await page.setInputFiles("input", renamed(rpak, "wasi:random/insecure-seed", "wasi:random/insecure-xxxx"));
  const error = "mods cannot import wasi:random/insecure-xxxx here";
  await waitFor("an error", () => log.some((l) => l.includes(error)), log);
  await page.close();
}

const repository = fileURLToPath(new URL("../../..", import.meta.url));

/** Starts `rune run --web` with `path`, and returns it with the address it says. */
async function runWeb(path: string, home: string): Promise<[ChildProcess, string]> {
  // In a process group, which Ctrl+C would end as a whole.
  const rune = spawn(join(repository, "target/debug/rune"), [`+${build.rune}`, "run", "--web", "--offline", path], {
    detached: true,
    env: { ...process.env, RUNE_HOME: home, RUNE_WEB_OPEN: "0" },
    stdio: ["ignore", "pipe", "inherit"],
  });
  let said = "";
  rune.stdout.on("data", (data) => (said += data));
  const address = () => said.match(/^Open (.*)$/m)?.[1];
  await waitFor("the address", () => address() || rune.exitCode !== null, [said]);
  assert.ok(address(), said);
  return [rune, address()!];
}

/** Runs a copy of the demo with `rune run --web`, changes it and reloads the page. Then its rpak. */
async function runsFromTheCommandLine(): Promise<void> {
  execFileSync("cargo", ["build", "--quiet", "--locked", "-p", "runeengine_cli"], { cwd: repository });
  const dir = mkdtempSync(join(tmpdir(), "rune-web-"));
  let rune: ChildProcess | undefined;
  try {
    const toolchain = join(dir, "home/toolchains", build.rune);
    mkdirSync(toolchain, { recursive: true });
    writeFileSync(join(toolchain, "toolchain.toml"),
      `version = "${build.rune}"\ncontracts = [1]\nexecutable = "rune-rt"\n`);
    symlinkSync(join(repository, "target/debug/web"), join(toolchain, "web"));
    const project = join(dir, "project");
    cpSync(new URL("../demo/hello_web", import.meta.url), project, { recursive: true });
    // As natively, the toolchain that is named runs it whatever it asks for.
    const manifest = join(project, "rune.toml");
    const toml = readFileSync(manifest, "utf8").replace('rune = ">=0.0.1"', 'rune = ">=9.0.1"');
    writeFileSync(manifest, toml);
    const rmod = join(project, "mods/spinner/rmod.toml");
    writeFileSync(rmod, readFileSync(rmod, "utf8").replace('rune = ">=0.0.1"', 'rune = ">=9.0.1"'));

    let address: string;
    [rune, address] = await runWeb(project, join(dir, "home"));

    const first = await runs(address);
    assert.deepEqual(first.prepared.cached, { files: false, mods: 0 });
    await first.page.close();

    writeFileSync(join(project, "assets/note.txt"), "changed");
    const second = await runs(address, "changed");
    const sizes = await second.page.evaluate(() =>
      (performance.getEntriesByType("resource") as PerformanceResourceTiming[])
        .filter((entry) => entry.name.endsWith("/runtime.js"))
        .map((entry) => [entry.transferSize, entry.decodedBodySize > 0]),
    );
    assert.deepEqual(sizes, [[0, true]], "it was downloaded again");
    assert.deepEqual(second.prepared.cached, { files: false, mods: 1 });
    const kept = await second.page.evaluate(async () => {
      const root = await navigator.storage.getDirectory();
      const rpaks = await (await root.getDirectoryHandle("rune")).getDirectoryHandle("rpaks");
      let count = 0;
      for await (const _ of rpaks.keys()) count += 1;
      return count;
    });
    assert.equal(kept, 1);
    await second.page.close();

    writeFileSync(manifest, "not a manifest");
    const broken = await open(address);
    const text = async () => (await broken.page.textContent("#message"))!;
    await waitFor("an error", async () => (await text()).startsWith("error"), broken.log);
    assert.match(await text(), /500 .*rune\.toml|500 .*TOML/);
    await broken.page.close();

    // Another site that made its name lead here.
    const status = await new Promise<number | undefined>((resolve, reject) =>
      request(new URL("project.rpak", address), { headers: { host: "example.com" } }, (r) =>
        resolve(r.resume().statusCode),
      )
        .on("error", reject)
        .end(),
    );
    assert.equal(status, 403);
    process.kill(-rune.pid!);

    [rune, address] = await runWeb(
      fileURLToPath(new URL("../target/www/hello_web.rpak", import.meta.url)),
      join(dir, "home"),
    );
    const { page } = await runs(address);
    await page.close();
  } finally {
    if (rune?.exitCode === null) process.kill(-rune.pid!);
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Exports the page with the demo, and runs that as a site would serve it. */
async function runsExported(): Promise<void> {
  const exe = join(repository, "target/debug/web/rune-web-server");
  const rpak = fileURLToPath(new URL("../target/www/hello_web.rpak", import.meta.url));
  const dir = mkdtempSync(join(tmpdir(), "rune-export-"));
  const site = join(dir, "site");
  const exports = (...args: string[]) => execFileSync(exe, ["export", ...args], { stdio: "pipe" });
  let exported: Server | undefined;
  try {
    exports(site, "--rpak", rpak);
    // Again, into what is there. What was compressed of files that change is out of date.
    const changed = ["index.html", "project.rpak", "pkg/build.js"];
    for (const name of [...changed, "other"]) writeFileSync(join(site, `${name}.br`), "old");
    exports(site, "--rpak", rpak);
    const left = changed.filter((name) => existsSync(join(site, `${name}.br`)));
    assert.deepEqual(left, compressed ? ["pkg/build.js"] : []);
    assert.ok(existsSync(join(site, "other.br")));
    exported = await serve(0, site);
    const { page } = await runs(`http://localhost:${portOf(exported)}/`);
    await page.close();
    hasTypes(site);

    writeFileSync(join(dir, "other"), "");
    assert.throws(() => exports(dir), /has other files in it/);
    assert.throws(() => exports(join(dir, "new"), "--rpak", join(dir, "other")), /invalid rpak/);
    assert.ok(!existsSync(join(dir, "new")));
  } finally {
    exported?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}

/** Checks a page in TypeScript that uses the types exported to `site`, and one that misuses them. */
function hasTypes(site: string): void {
  const tsc = fileURLToPath(new URL("../node_modules/typescript/bin/tsc", import.meta.url));
  const check = (code: string) => {
    writeFileSync(join(site, "page.ts"), `import { run, type Prepared } from "./rune-web.js";\n${code}`);
    const options = ["--ignoreConfig", "--noEmit", "--strict", "--target", "esnext", "--module", "nodenext"];
    execFileSync(process.execPath, [tsc, ...options, "--types", "", "page.ts"], { cwd: site, stdio: "pipe" });
  };
  const uses = `const ran = await run("a.rpak", { canvas: "#game" });
const prepared: Prepared = ran;
const [file]: File[] = prepared.assets.map(([, file]) => file);
const time: Float64Array = ran.runtime.mod_time();
export { file, time };
`;
  writeFileSync(join(site, "package.json"), '{ "type": "module" }');
  check(uses);
  const fails = (code: string, message: RegExp) =>
    assert.throws(() => check(code), (e: { stdout: Buffer }) => message.test(e.stdout.toString()));
  fails('await run("a.rpak", {});', /'canvas' is missing/);
  // `any` would let these through.
  fails(uses.replace("mod_time", "no_such"), /'no_such' does not exist/);
  fails(uses.replace("prepared.assets", "prepared.no_such"), /'no_such' does not exist/);
}

/** `archive` with `to` wherever it has `from`. */
function renamed(archive: Buffer, from: string, to: string): Upload {
  assert.equal(from.length, to.length);
  const tar = gunzipSync(archive).toString("latin1");
  assert.ok(tar.includes(from));
  const buffer = gzipSync(Buffer.from(tar.replaceAll(from, to), "latin1"));
  return { name: "renamed.rpak", mimeType: "", buffer };
}

/** `archive` with `from` replaced by `to`, of the same length, in the file at `path`. */
function edited(archive: Buffer, path: string, from: string, to: string): Buffer {
  assert.equal(from.length, to.length);
  const tar = gunzipSync(archive);
  const start = tar.indexOf(path);
  const at = tar.indexOf(from, start);
  assert.ok(start >= 0 && at >= 0);
  tar.write(to, at, "latin1");
  return gzipSync(tar);
}

const interfaceRpak = pack("interface");
const stdRpak = readFileSync(pack("std"));
try {
  const first = await runs();
  assert.deepEqual(first.prepared.cached, { files: false, mods: 0 });
  console.log(`first run: ready in ${first.prepared.seconds} s`);
  if (process.argv[2]) await first.page.screenshot({ path: process.argv[2] });
  await first.page.close();

  const runtime = `/pkg/${build.runtime}/runtime_bg.wasm`;
  assert.ok(asked.includes(runtime), asked.join("\n"));
  asked = [];
  const second = await runs();
  // Of the build, only which one it is. The runtime is too large for the browser to keep unless it
  // is compressed.
  const again = compressed ? ["/pkg/build.js"] : ["/pkg/build.js", runtime];
  assert.deepEqual(asked.filter((path) => path.startsWith("/pkg/")).sort(), again);
  assert.deepEqual(second.prepared.cached, { files: true, mods: 1 });
  console.log(`second run: ready in ${second.prepared.seconds} s, from OPFS`);
  await second.page.close();

  if (compressed) {
    await compressedFilesMatch();
    console.log("compressed files: match");
  }

  await interfaceWorks(interfaceRpak);
  console.log("interface: works");

  await stdWorks({ name: "std.rpak", mimeType: "", buffer: stdRpak });
  await unknownImportFails(stdRpak);
  console.log("std: works");

  await runsFromTheCommandLine();
  console.log("rune run --web: works");

  await runsExported();
  console.log("export: works");

  const rpak = readFileSync(new URL("../target/www/hello_web.rpak", import.meta.url));
  await fails(Buffer.from("not an rpak"), /invalid rpak archive/);
  await fails(
    edited(rpak, "rune.toml", 'rune = ">=0.0.1"', 'rune = ">=9.0.1"'),
    /needs Rune `>=9\.0\.1`, but this runtime is \d/,
  );
  // Only what the compiler here made may reach the runtime, never compiled code from an rpak.
  await fails(
    edited(rpak, "mods/spinner/spinner.wasm", "\0asm", "\x7fELF"),
    /mod `spinner` cannot be compiled/,
  );
  console.log("bad rpaks: refused");
} finally {
  await browser.close();
  server.close();
}
