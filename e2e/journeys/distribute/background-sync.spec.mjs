// Background sync and updatable skills (decisions 0081 and 0082), driven as the owner would:
// one passkey tap on Home (Go live) makes routine syncing Live for 24 hours, a routine save then reaches
// the machines with no second tap, and Lock ends it. Settings' Live duration picks a
// longer one, up to Never expire (decision "Configurable background sync key lifetime"). Auto-update has a default on
// Settings and a per-skill switch in a tracked skill's drawer on Skills. Update all and Add
// from GitHub run against the GitHub stand-in (lib/github.mjs); nothing reaches the network.
//
// Seed: acme/skills has `tone` at v1 (first commit) and v2 (HEAD), plus `brief` (plain) and
// `runner` (an executable script) at HEAD. Knowledge holds tone at v1, recorded in the
// global lock outside git, so tone is tracked and has a clean update waiting.

import AxeBuilder from "@axe-core/playwright";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { test, expect, shot } from "../../lib/owner.mjs";
import { git, sandboxEnv } from "../../lib/world.mjs";
import { lastCommit } from "../../lib/catalog.mjs";
import { remoteHead, updateCount } from "../../lib/distribute.mjs";
import { githubEnv, serveGitHub } from "../../lib/github.mjs";

const md = (name, lines) => `---\nname: ${name}\ndescription: ${name} from acme\n---\n${lines.join("\n")}\n`;
const V1 = { "skills/tone/SKILL.md": md("tone", ["Write plainly."]) };
const V2 = {
  "skills/tone/SKILL.md": md("tone", ["Write plainly and briefly."]),
  "skills/brief/SKILL.md": md("brief", ["Keep it short."]),
  "skills/runner/SKILL.md": md("runner", ["Run the script."]),
  "skills/runner/run.sh": "#!/bin/sh\necho run\n",
};

function write(file, text) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
  if (file.endsWith(".sh")) fs.chmodSync(file, 0o755);
}

function seedTracked(world) {
  const run = (cwd, ...args) => execFileSync("git", args, { cwd, env: sandboxEnv(world.home), encoding: "utf8" }).trim();
  const upstream = path.join(world.root, "upstream/acme-skills");
  fs.mkdirSync(upstream, { recursive: true });
  run(upstream, "init", "-q", "-b", "main");
  for (const [rel, text] of Object.entries(V1)) write(path.join(upstream, rel), text);
  run(upstream, "add", "-A");
  run(upstream, "commit", "-q", "-m", "v1");
  const v1 = run(upstream, "rev-parse", "HEAD");
  for (const [rel, text] of Object.entries(V2)) write(path.join(upstream, rel), text);
  run(upstream, "add", "-A");
  run(upstream, "commit", "-q", "-m", "v2");
  world.upstream = upstream;

  write(path.join(world.knowledge, "skills/tone/SKILL.md"), V1["skills/tone/SKILL.md"]);
  run(world.knowledge, "add", "-A");
  run(world.knowledge, "commit", "-q", "-m", "Install tone from acme/skills");
  run(world.knowledge, "push", "-q");
  const record = {
    source: "acme/skills",
    sourceType: "github",
    sourceUrl: "https://github.com/acme/skills.git",
    skillPath: "skills/tone/SKILL.md",
    skillFolderHash: run(upstream, "rev-parse", `${v1}:skills/tone`),
    installedAt: "2026-01-01T00:00:00.000Z",
    updatedAt: "2026-01-01T00:00:00.000Z",
  };
  write(path.join(world.home, ".local/state/skills/.skill-lock.json"), JSON.stringify({ version: 3, skills: { tone: record } }, null, 2));
}

test.use({ worldOptions: { tag: "background-sync", seedWith: seedTracked, env: githubEnv } });
test.describe.configure({ mode: "serial" });

let gh;
test.beforeAll(async ({ world }) => {
  gh = await serveGitHub(world, { "acme/skills": world.upstream });
});
test.afterAll(async () => {
  expect(gh.refused, "the hub asked nothing but the GitHub stand-in").toEqual([]);
  await gh.close();
});

const taps = async (auth) => (await auth.credentials())[0].signCount;
const placements = (world) => git(world, world.knowledge, "show", "HEAD:mixtape/placements.toml");

/** Serious and critical axe violations on the page as it is now. */
async function axe(page) {
  const { violations } = await new AxeBuilder({ page }).analyze();
  return violations
    .filter((v) => v.impact === "serious" || v.impact === "critical")
    .flatMap((v) => v.nodes.map((n) => `${v.id}: ${n.target.join(" ")}`));
}

/** A skill's row in Add from GitHub's list. */
const foundRow = (list, name) => list.locator("li", { has: list.page().locator(".row-name", { hasText: new RegExp(`^${name}$`) }) });

/** The page never scrolls sideways (phone width included). */
async function noSideScroll(page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBeLessThanOrEqual(0);
}

test("one tap goes Live; a routine save then sends with no second tap; Lock locks it", async ({ owner, world, auth }) => {
  // The first update is always signed with the passkey: Home leaves background sync out until then.
  await owner.goto("/");
  await expect(owner.locator("section[data-sync]")).toHaveCount(0);
  const first = await taps(auth);
  await owner.locator("section.get-started").getByRole("button", { name: "Send" }).click();
  await owner.waitForURL(/\/\?sent=1/);
  expect(await taps(auth), "the first update takes one tap").toBe(first + 1);

  const band = owner.locator("section[data-sync]");
  await expect(band).toHaveAttribute("data-sync", "locked");
  await expect(band).toContainText("Locked");
  await noSideScroll(owner);
  await shot(owner, "home: background sync locked");

  const before = await taps(auth);
  await owner.goto("/");
  await band.getByRole("button", { name: "Go live" }).click();
  await expect(band).toHaveAttribute("data-sync", "live");
  await expect(band).toContainText(/Live · (23h 59m|24h 0m) left/);
  await expect(band.getByRole("button", { name: "Lock", exact: true })).toBeVisible();
  expect(await taps(auth), "unlocking takes one tap").toBe(before + 1);
  await noSideScroll(owner);
  await shot(owner, "home: background sync unlocked");

  await owner.goto("/settings");
  const section = owner.locator("#background-sync");
  await expect(section.locator(".section-head .count")).toHaveText("Live");
  await expect(section).toContainText(/Live until .*\d\d:\d\d UTC/);
  // What syncs on its own and what always asks sits behind Live sync's (i).
  await section.getByRole("button", { name: "About Live sync" }).click();
  await expect(section.getByRole("tooltip")).toBeVisible();
  await expect(section.getByRole("tooltip")).toContainText("Always asks for your passkey");
  await owner.keyboard.press("Escape");
  await expect(section.getByRole("tooltip")).toBeHidden();
  await noSideScroll(owner);
  await shot(owner, "settings: background sync unlocked");

  // A routine save: committed, signed by the hub's delegation and sent, with no prompt.
  const updates = await updateCount(owner);
  const unlocked = await taps(auth);
  await owner.goto("/memory/user-tz/edit");
  const text = owner.locator("#editor-text");
  await text.fill((await text.inputValue()).replace("Eastern.", "Eastern, synced on its own."));
  await owner.getByRole("button", { name: "Save" }).click();
  await owner.waitForURL(/sent=1/);
  await expect(owner.locator(".flash")).toHaveText("Saved");
  await shot(owner, "routine save sent without a tap");
  expect(await taps(auth), "no second passkey tap").toBe(unlocked);
  expect(remoteHead(world, "Knowledge")).toBe(git(world, world.knowledge, "rev-parse", "HEAD"));
  expect(await updateCount(owner), "the save became the next update").toBe(updates + 1);

  // Lock now on Home returns to Home, locked.
  await owner.goto("/");
  await band.getByRole("button", { name: "Lock", exact: true }).click();
  await owner.waitForURL((u) => u.pathname === "/");
  await expect(band).toHaveAttribute("data-sync", "locked");
  await owner.goto("/settings");
  await expect(section.locator(".section-head .count")).toHaveText("Locked");
  await expect(section.getByRole("button", { name: "Go live" })).toBeVisible();
  await shot(owner, "settings: background sync locked again");
});

test("a closed passkey prompt leaves sync Locked and says so", async ({ owner, auth }) => {
  await owner.goto("/settings");
  const section = owner.locator("#background-sync");
  await auth.refuse();
  try {
    await section.getByRole("button", { name: "Go live" }).click();
    await expect(section.getByRole("alert")).toContainText(/sync stays Locked|passkey/i);
  } finally {
    await auth.refuse(false);
  }
  await expect(section.locator(".section-head .count")).toHaveText("Locked");
  await shot(owner, "settings: unlock cancelled");
});

test("Live duration: 1 week goes live in one step, Never expire shows no expiry and still syncs routine saves, Lock locks it", async ({ owner, world, auth }) => {
  await owner.goto("/settings");
  const section = owner.locator("#background-sync");
  const lifetime = section.getByLabel("Live duration", { exact: true });
  await expect(lifetime).toHaveValue("24h");
  await noSideScroll(owner);
  await shot(owner, "settings: key lifetime picker");

  // Picking 1 week counts at once: going live without Save asks for a week and keeps it.
  await lifetime.selectOption("1w");
  const week = section.getByRole("button", { name: "Go live" });
  await expect(week).toBeVisible();
  const before = await taps(auth);
  await week.click();
  await expect(section.locator(".section-head .count")).toHaveText("Live");
  expect(await taps(auth), "unlocking takes one tap").toBe(before + 1);
  await expect(section).toContainText(/Live until \d{4}-\d\d-\d\d \d\d:\d\d UTC/);
  await expect(section).toContainText(/(6d 23h|7d 0h) left/);
  await expect(section.getByLabel("Live duration", { exact: true })).toHaveValue("1w");
  await shot(owner, "settings: unlocked for a week");
  await section.getByRole("button", { name: "Lock", exact: true }).click();
  await owner.waitForURL(/\/settings/);
  await expect(section.locator(".section-head .count")).toHaveText("Locked");
  await owner.goto("/");
  await expect(owner.locator("section[data-sync]").getByRole("button", { name: "Go live" })).toBeVisible();

  // Never expire, saved with the picker's own Save.
  await owner.goto("/settings");
  await section.getByLabel("Live duration", { exact: true }).selectOption("never");
  await section.locator("#sync-lifetime").getByRole("button", { name: "Save" }).click();
  await owner.waitForURL(/flash=saved/);
  await expect(section.getByLabel("Live duration", { exact: true })).toHaveValue("never");
  await expect(section).toContainText("Go live until you lock it.");
  const never = section.getByRole("button", { name: "Go live" });
  await expect(never).toBeVisible();
  const locked = await taps(auth);
  await never.click();
  await expect(section.locator(".section-head .count")).toHaveText("Live");
  expect(await taps(auth), "unlocking takes one tap").toBe(locked + 1);
  await expect(section).toContainText("Live · no expiry");
  await expect(section.locator("[data-expires-at]")).toHaveCount(0);
  await expect(section.getByRole("button", { name: "Lock", exact: true })).toBeVisible();
  expect(await axe(owner)).toEqual([]);
  await noSideScroll(owner);
  await shot(owner, "settings: unlocked with no expiry");

  const band = owner.locator("section[data-sync]");
  await owner.goto("/");
  await expect(band).toHaveAttribute("data-sync", "live");
  await expect(band).toContainText("Live · no expiry");
  await expect(band.locator("[data-expires-at]")).toHaveCount(0);
  expect(await axe(owner)).toEqual([]);
  await noSideScroll(owner);
  await shot(owner, "home: background sync unlocked, no expiry");

  // A routine save still sends on its own, with no tap.
  const updates = await updateCount(owner);
  const unlocked = await taps(auth);
  await owner.goto("/memory/user-tz/edit");
  const text = owner.locator("#editor-text");
  await text.fill(`${(await text.inputValue()).trimEnd()}\nKept in sync without expiry.\n`);
  await owner.getByRole("button", { name: "Save" }).click();
  await owner.waitForURL(/sent=1/);
  await expect(owner.locator(".flash")).toHaveText("Saved");
  expect(await taps(auth), "no second passkey tap").toBe(unlocked);
  expect(remoteHead(world, "Knowledge")).toBe(git(world, world.knowledge, "rev-parse", "HEAD"));
  expect(await updateCount(owner), "the save became the next update").toBe(updates + 1);
  await shot(owner, "routine save sent under a key with no expiry");

  // Lock now ends it.
  await owner.goto("/");
  await band.getByRole("button", { name: "Lock", exact: true }).click();
  await owner.waitForURL((u) => u.pathname === "/");
  await expect(band).toHaveAttribute("data-sync", "locked");
  await expect(band.getByRole("button", { name: "Go live" })).toBeVisible();
  await expect(band).toContainText("on their own until you lock it");
  await shot(owner, "home: locked again, next unlock until locked");
});

test("Auto-update: the default on Settings and one skill's own setting on Skills", async ({ owner, world }) => {
  await owner.goto("/settings");
  const all = owner.getByRole("switch", { name: "Auto-update tracked skills" });
  await expect(all).toHaveAttribute("aria-checked", "false");
  await all.click();
  await owner.waitForURL(/\/settings\?/);
  await expect(owner.getByRole("switch", { name: "Auto-update tracked skills" })).toHaveAttribute("aria-checked", "true");
  expect(placements(world)).toMatch(/auto-update-all = true/);
  await shot(owner, "settings: auto-update on");

  // Skills: the toolbar leads to Updates and Add from GitHub; tone's drawer has its switch.
  await owner.goto("/skills");
  await expect(owner.getByRole("link", { name: "Updates", exact: true })).toHaveAttribute("href", "/skills/updates");
  await expect(owner.getByRole("link", { name: "Add from GitHub" })).toHaveAttribute("href", "/skills/add-github");
  await owner.locator("summary", { has: owner.locator(".row-name", { hasText: /^tone$/ }) }).click();
  const tone = owner.getByRole("switch", { name: /^Auto-update tone/ });
  await expect(tone).toHaveAttribute("aria-checked", "true");
  await expect(tone).toContainText("On · follows the default");
  await shot(owner, "skills: tone follows the default");
  await tone.click();
  await owner.waitForURL(/open=private(%2F|\/)tone.*saved=/);
  await expect(tone).toHaveAttribute("aria-checked", "false");
  await expect(tone).toContainText("Off (override)");
  expect(placements(world)).toMatch(/auto-update = false/);
  await shot(owner, "skills: tone opted out");

  await owner.getByRole("button", { name: "Use the default" }).click();
  await owner.waitForURL(/open=private(%2F|\/)tone.*saved=/);
  await expect(tone).toContainText("On · follows the default");
  expect(placements(world)).not.toMatch(/auto-update = false/);
  // A project's Skills keeps the project for Add from GitHub.
  await owner.goto("/skills?scope=shop");
  await expect(owner.getByRole("link", { name: "Add from GitHub" })).toHaveAttribute("href", "/skills/add-github?scope=shop");
});

test("Update all lists what can go in one go and updates the ticked skills", async ({ owner, world }) => {
  await owner.goto("/skills/updates/all");
  await expect(owner.locator("#update-all")).toContainText("Not checked yet.");
  await owner.getByRole("button", { name: "Check for updates" }).click();
  await owner.waitForURL(/\/skills\/updates\?checked=1/);
  await noSideScroll(owner);
  await shot(owner, "skill updates after a check");
  await owner.getByRole("link", { name: "Update all (1)" }).click();
  await owner.waitForURL(/\/skills\/updates\/all/);

  const tick = owner.getByRole("checkbox", { name: /tone/ });
  await expect(tick).toBeChecked();
  await expect(owner.locator(".preview-list li", { hasText: "tone" }).locator(".row-kind")).toHaveText("Clean");
  await expect(owner.locator(".preview-foot")).toContainText("Saving asks for one passkey tap");
  expect(await axe(owner)).toEqual([]);
  await noSideScroll(owner);
  await shot(owner, "update all preview");
  expect(gh.hits.length, "the preview reuses the check").toBeGreaterThan(0);

  await owner.getByRole("button", { name: "Update selected" }).click();
  await owner.waitForURL(/\/skills\/updates\?/);
  const commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Update tone from acme/skills");
  expect(git(world, world.knowledge, "show", "HEAD:skills/tone/SKILL.md")).toContain("Write plainly and briefly.");
});

test("Add from GitHub finds skills, starts flagged ones unticked and adds the chosen", async ({ owner, world }) => {
  await owner.goto("/skills/add-github");
  await expect(owner.getByRole("heading", { name: "Find skills in a repo" })).toBeVisible();
  await expect(owner.getByLabel("Repository")).toHaveAttribute("required", "");
  await expect(owner.getByLabel("Add to")).toHaveValue("global");
  expect(await axe(owner)).toEqual([]);
  await shot(owner, "add from github: find");

  await owner.getByLabel("Repository").fill("acme/skills");
  await owner.getByRole("button", { name: "Discover skills" }).click();
  await owner.waitForURL(/\/skills\/add-github\/discover/);
  const found = owner.locator("#discovered");
  await expect(found.getByRole("heading", { name: "Choose what to add" })).toBeVisible();
  await expect(found.getByRole("checkbox", { name: /^tone/ })).toBeDisabled();
  await expect(foundRow(found, "tone")).toContainText("Already in Mixtape");
  await expect(found.getByRole("checkbox", { name: /^brief/ })).toBeChecked();
  await expect(found.getByRole("checkbox", { name: /^runner/ })).not.toBeChecked();
  await expect(foundRow(found, "runner")).toContainText("Executable script (0755)");
  await expect(found.locator('input[name="pin"]')).toHaveCount(3);
  expect(await axe(owner)).toEqual([]);
  await noSideScroll(owner);
  await shot(owner, "add from github: choose");

  await found.getByRole("button", { name: "Add selected" }).click();
  await owner.waitForURL((u) => !u.pathname.startsWith("/skills/add-github"));
  const commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Add skill brief from acme/skills");
  expect(commit.files).toEqual(["skills/brief/SKILL.md"]);
});
