// Measures mods in Chromium: node bench.ts
// Needs what test.ts does. The time is that of the systems of mods, not of the frame.
import { chromium } from "playwright";
import { pack } from "./bench/pack.ts";
import { portOf, serve } from "./serve.ts";

const SECONDS = 4;

const rpaks = ["idle", "entities", "compute"].map((feature) => ({ feature, rpak: pack(feature) }));
const server = await serve(0);
const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
try {
  for (const { feature, rpak } of rpaks) {
    const context = await browser.newContext({ viewport: { width: 320, height: 240 } });
    const page = await context.newPage();
    const errors: string[] = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("console", (m) => /ERROR|panicked/.test(m.text()) && errors.push(m.text()));
    const greeted = page.waitForEvent("console", (m) => m.text().includes("Hello from bench!"));
    await page.goto(`http://localhost:${portOf(server)}/`);
    await page.setInputFiles("input", rpak);
    await greeted;
    await page.waitForFunction(() => window.prepared !== undefined);
    // The first frames are not measured: the engine still optimizes the mod.
    await page.waitForTimeout(2000);
    const [frames, ms] = await page.evaluate(async (seconds) => {
      const { runtime } = window.prepared!;
      runtime.mod_time();
      await new Promise((resolve) => setTimeout(resolve, seconds * 1000));
      return Array.from(runtime.mod_time());
    }, SECONDS);
    if (errors.length > 0) throw new Error(errors.join("\n"));
    const time = (ms / frames).toFixed(2);
    console.log(`${feature.padEnd(10)}${time} ms a frame, ${frames} frames`);
    await context.close();
  }
} finally {
  await browser.close();
  server.close();
}
