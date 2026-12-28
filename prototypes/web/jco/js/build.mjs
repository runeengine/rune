// Bundles the backend's JavaScript: node build.mjs <directory>
import { build } from "esbuild";
import { copyFileSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const out = resolve(process.argv[2]);
rmSync(out, { recursive: true, force: true });
await build({
  absWorkingDir: fileURLToPath(new URL(".", import.meta.url)),
  entryPoints: ["compiler.js", "host.js"],
  outdir: join(out, "js"),
  bundle: true,
  minify: true,
  format: "esm",
  target: "es2022",
  // For Node.js, behind a check of where it runs.
  external: ["node:*"],
  logLevel: "warning",
});

// The compiler loads its wasm from `../vendor`, which esbuild leaves as it is.
const vendor = fileURLToPath(
  new URL("../vendor/", import.meta.resolve("@bytecodealliance/jco-transpile")),
);
mkdirSync(join(out, "vendor"), { recursive: true });
for (const name of readdirSync(vendor)) {
  if (/^js-component-bindgen-component\.core\d*\.wasm$/.test(name)) {
    copyFileSync(join(vendor, name), join(out, "vendor", name));
  }
}
