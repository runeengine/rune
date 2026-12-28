// Bundles the JavaScript here: node build.mjs <directory>
import { build } from "esbuild";
import { rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const out = resolve(process.argv[2]);
rmSync(out, { recursive: true, force: true });
await build({
  absWorkingDir: fileURLToPath(new URL(".", import.meta.url)),
  entryPoints: ["host.js"],
  outdir: join(out, "js"),
  bundle: true,
  minify: true,
  format: "esm",
  target: "es2022",
  // For Node.js, behind a check of where it runs.
  external: ["node:*"],
  logLevel: "warning",
});
