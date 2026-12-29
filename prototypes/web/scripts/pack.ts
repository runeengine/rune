// Builds the mod in ../bench and an rpak with it, for bench.ts and test.ts.
import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../bench", import.meta.url));

const run = (...args: string[]) => execFileSync("cargo", args, { stdio: ["ignore", "ignore", "inherit"] });

/** The path of an rpak with the mod that has `feature`. */
export function pack(feature: string): string {
  const manifest = ["--manifest-path", join(root, "Cargo.toml")];
  run("build", "--quiet", "--locked", "--release", "--target", "wasm32-wasip2", ...manifest,
    "--features", feature);
  const project = join(root, "target/projects", feature);
  const mod = join(project, "mods/bench");
  rmSync(project, { recursive: true, force: true });
  mkdirSync(mod, { recursive: true });
  cpSync(join(root, "target/wasm32-wasip2/release/bench.wasm"), join(mod, "bench.wasm"));
  writeFileSync(join(mod, "rmod.toml"),
    `[mod]\nname = "bench"\nversion = "0.1.0"\ndescription = "Measured"\nentry = "bench.wasm"\n`);
  writeFileSync(join(project, "rune.toml"),
    `[project]\nname = "${feature}"\nversion = "0.1.0"\nrune = ">=0.0.1"\n\n[mods]\nbench = { path = "mods/bench" }\n`);
  const rpak = `${project}.rpak`;
  run("run", "--quiet", "--manifest-path", join(root, "../../../Cargo.toml"),
    "-p", "runeengine_cli", "--", "pack", "--offline", project, "--output", rpak);
  return rpak;
}
