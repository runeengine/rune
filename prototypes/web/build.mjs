// Builds the prototype: the wasm modules and glue in www/pkg, and the demo's rpak. Then it puts
// what `rune run --web` starts in the toolchain directory given, target/debug by default, as `web`.
//
//   ./build.sh [toolchain directory]      build.cmd [toolchain directory], on Windows
//
// Needs rustup. Run it again after a change; `node serve.mjs` serves www.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const windows = process.platform === "win32";
const exe = windows ? ".exe" : "";
const web = fileURLToPath(new URL(".", import.meta.url));
const root = resolve(web, "../..");
const toolchain = resolve(process.argv[2] ?? join(root, "target/debug"));
// Paths below are relative to here.
process.chdir(web);

function run(command, args, options) {
  execFileSync(command, args, { stdio: "inherit", ...options });
}

function wasmBindgen() {
  const [, version] = readFileSync("Cargo.toml", "utf8").match(/^wasm-bindgen = "=(.*)"/m);
  const installed = resolve(`target/tools/bin/wasm-bindgen${exe}`);
  const command = process.env.WASM_BINDGEN || installed;
  let found;
  try {
    found = execFileSync(command, ["--version"], { encoding: "utf8", stdio: "pipe" }).trim();
  } catch {
    // It is not there.
  }
  if (found === `wasm-bindgen ${version}`) return command;
  run("cargo", ["install", "wasm-bindgen-cli", "--version", version, "--locked", "--root", "target/tools"]);
  return installed;
}

/** Tells apart what was built from other files. */
function id(paths) {
  const hash = createHash("sha256");
  for (const path of paths) hash.update(readFileSync(path));
  return hash.digest("hex").slice(0, 16);
}

/** The files in `dir`, always in the same order. */
function files(dir) {
  return readdirSync(dir).sort().map((name) => join(dir, name));
}

run("rustup", ["target", "add", "wasm32-unknown-unknown", "wasm32-wasip2"]);
const bindgen = wasmBindgen();

// One at a time: built together, each would get the features the other turns on.
for (const crate of ["front", "runtime"]) {
  run("cargo", ["build", "--locked", "--release", "--target", "wasm32-unknown-unknown", "-p", crate]);
  run(bindgen, ["--target", "web", "--no-typescript", "--remove-name-section", "--out-dir", "www/pkg",
    `target/wasm32-unknown-unknown/release/${crate}.wasm`]);
}

// On Windows npm is a script, which only a shell starts.
run("npm", ["ci", "--prefix", "jco/js", "--no-audit", "--no-fund"], { shell: windows });
run(process.execPath, ["jco/js/build.mjs", "www/pkg/jco"]);

// What compiled mods are kept by: they fit only the jco they were made with.
const [, rune] = readFileSync(join(root, "crates/rune/Cargo.toml"), "utf8").match(/^version = "(.*)"/m);
const build = {
  rune,
  id: `${rune}-${id(["www/pkg/front_bg.wasm"])}`,
  jco: `jco-${id([...files("www/pkg/jco/js"), ...files("www/pkg/jco/vendor")])}`,
};
writeFileSync("www/pkg/build.js", `export default ${JSON.stringify(build, null, 2)};\n`);

run("cargo", ["build", "--locked", "--release", "--target", "wasm32-wasip2",
  "--manifest-path", "demo/spinner/Cargo.toml"]);
copyFileSync("demo/spinner/target/wasm32-wasip2/release/spinner.wasm",
  "demo/hello_web/mods/spinner/spinner.wasm");
run("cargo", ["run", "--quiet", "--manifest-path", join(root, "Cargo.toml"),
  "-p", "runeengine_rpak", "--example", "pack", "--", "demo/hello_web", "www/hello_web.rpak"]);

run("cargo", ["build", "--locked", "--release", "-p", "rune-rt-web"]);
const installed = join(toolchain, "web");
mkdirSync(installed, { recursive: true });
try {
  copyFileSync(`target/release/rune-rt-web${exe}`, join(installed, `rune-rt-web${exe}`));
} catch (e) {
  throw new Error(`${e.message}\nIf \`rune run --web\` is running, stop it first.`);
}
rmSync(join(installed, "www"), { recursive: true, force: true });
mkdirSync(join(installed, "www"));
for (const name of ["index.html", "rune-web.js", "worker.js", "pkg"]) {
  cpSync(join("www", name), join(installed, "www", name), { recursive: true });
}
console.log(`installed ${installed}`);
