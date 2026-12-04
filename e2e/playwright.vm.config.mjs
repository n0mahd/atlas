// The VM level (npm run verify:vm): journeys in vm/journeys that boot real stock Linux
// machines under KVM (lib/vm.mjs) against a throwaway hub, with the owner in Chromium as
// in every other journey. Needs the images from `npm run vm:bake`; global setup says how
// to get them when they're missing. One worker: each spec boots two or three VMs.
// Evidence goes to target/verify/<run>, as with playwright.config.mjs.

import { defineConfig, devices } from "@playwright/test";
import fs from "node:fs";
import path from "node:path";

const repo = path.resolve(import.meta.dirname, "..");
if (!process.env.MIXTAPE_VERIFY_RUN) {
  const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
  process.env.MIXTAPE_VERIFY_RUN = path.join(repo, "target/verify", `vm-${stamp}`);
  fs.mkdirSync(process.env.MIXTAPE_VERIFY_RUN, { recursive: true });
  const latest = path.join(repo, "target/verify/latest");
  fs.rmSync(latest, { force: true });
  fs.symlinkSync(process.env.MIXTAPE_VERIFY_RUN, latest);
}
const run = process.env.MIXTAPE_VERIFY_RUN;

const chromium = { browserName: "chromium", launchOptions: { executablePath: process.env.MIXTAPE_VERIFY_CHROMIUM } };

export default defineConfig({
  testDir: "vm/journeys",
  testMatch: ["**/*.spec.mjs"],
  globalSetup: "./lib/vm-global-setup.mjs",
  outputDir: path.join(run, "results"),
  // Each step waits on real systemd timers (every minute) and real reboots.
  timeout: 20 * 60 * 1000,
  expect: { timeout: 10000 },
  fullyParallel: false,
  workers: 1,
  retries: 0,
  reporter: [
    ["list"],
    ["html", { outputFolder: path.join(run, "report"), open: "never" }],
    ["json", { outputFile: path.join(run, "results.json") }],
  ],
  use: { trace: "on", screenshot: "on", video: "retain-on-failure", ...chromium },
  // Desktop width only: the phone layouts are the main suite's job, the machines are this one's.
  projects: [{ name: "desktop", use: { ...devices["Desktop Chrome"], ...chromium, viewport: { width: 1366, height: 900 } } }],
});
