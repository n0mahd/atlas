// The skill library (documents/skills.md, "The skill library"): New skill, Delete…, the
// Select bar's bulk turn on/off, move and delete (each through a confirmation listing what
// changes), and the read-only file viewer. Every change is one commit per repo, the
// destination first; Knowledge changes are sent with a passkey tap.
//
// Seed: Claude Code and Codex set up on the hub's machine, and four throwaway private
// skills (alpha, beta, gamma, delta) for the bulk journeys.

import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { test, expect, shot, allowConsole } from "../../lib/owner.mjs";
import { git } from "../../lib/world.mjs";
import { atHead, lastCommit } from "../../lib/catalog.mjs";
import {
  agentsOnHub,
  commitSeed,
  commitsSince,
  filesOf,
  placements,
  press,
  remoteHead,
  skillMd,
  tomlTable,
  write,
} from "../../lib/library.mjs";

const BULK = ["alpha", "beta", "gamma", "delta"];

test.use({
  worldOptions: {
    tag: "library",
    seedWith: (world) => {
      agentsOnHub(world, ".claude", ".codex");
      for (const n of BULK) write(path.join(world.knowledge, `skills/${n}/SKILL.md`), skillMd(n, `The ${n} skill`));
      commitSeed(world, world.knowledge, "Add skills for the bulk journeys");
    },
  },
});
test.describe.configure({ mode: "serial" });

const REFUSED = /status of 4\d\d/;
const title = (page) => page.locator("header.masthead h1");
const shop = (world) => path.join(world.projectsDir, "shop");
const pick = (page, name) => page.getByLabel(`Choose ${name}`, { exact: true });

test("New skill: the browser refuses a bad name, the hub refuses a taken one", async ({ owner, world }) => {
  const before = lastCommit(world, world.knowledge).sha;
  await owner.goto("/skills");
  await owner.getByRole("link", { name: "New skill" }).click();
  await expect(owner).toHaveURL(/\/skills\/new/);
  await expect(title(owner)).toHaveText("New skill");
  await shot(owner, "new skill form");

  // Not a name agents accept: the browser won't send it.
  await owner.getByLabel("Name").fill("Bad Name");
  await owner.getByLabel("One-line description").fill("Anything");
  await owner.getByRole("button", { name: "Create" }).click();
  expect(await owner.getByLabel("Name").evaluate((e) => e.validity.patternMismatch)).toBe(true);
  await expect(owner).toHaveURL(/\/skills\/new/);

  // A valid name that a skill already has: the hub refuses it in place.
  allowConsole(owner, REFUSED);
  await owner.getByLabel("Name").fill("deploy");
  await owner.getByRole("button", { name: "Create" }).click();
  await expect(owner.locator("form.new-skill [data-error]")).toHaveText(/A skill named deploy already exists/);
  await shot(owner, "taken name refused");
  expect(lastCommit(world, world.knowledge).sha, "nothing committed").toBe(before);
});

test("New skill in Global commits it to Knowledge and sends it", async ({ owner, world }) => {
  await owner.goto("/skills/new");
  await owner.getByLabel("Name").fill("weekly-report");
  await owner.getByLabel("One-line description").fill("Summarise the week's merged work");
  await expect(owner.getByLabel("Global")).toBeChecked();
  await press(owner, owner.getByRole("button", { name: "Create" }), /\/skills\/private\/weekly-report/);
  await expect(title(owner)).toHaveText("weekly-report");
  await expect(owner.locator(".lede")).toHaveText("Summarise the week's merged work");
  await shot(owner, "weekly-report created");

  const commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Create skill weekly-report in Atlas");
  expect(commit.files).toEqual(["skills/weekly-report/SKILL.md"]);
  expect(atHead(world, world.knowledge, "skills/weekly-report/SKILL.md")).toMatch(/^---\nname: weekly-report\ndescription: "?Summarise the week's merged work"?\n---\n/);
  expect(remoteHead(world, "Knowledge")).toBe(commit.sha);
});

test("New skill in a project commits it to the project's .agents/skills", async ({ owner, world }) => {
  const kBefore = lastCommit(world, world.knowledge).sha;
  await owner.goto("/skills?scope=shop");
  await owner.getByRole("link", { name: "New skill" }).click();
  await owner.getByLabel("Name").fill("refund-policy");
  await owner.getByLabel("One-line description").fill("Explain the shop's refund rules");
  await owner.getByLabel("This project (shop)").check();
  await press(owner, owner.getByRole("button", { name: "Create" }), /\/skills\/shop\/refund-policy/);
  await expect(owner.locator("dl.facts")).toContainText("The shop repo");
  await shot(owner, "refund-policy created in shop");

  const commit = lastCommit(world, shop(world));
  expect(commit.subject).toBe("Create skill refund-policy in Atlas");
  expect(commit.files).toEqual([".agents/skills/refund-policy/SKILL.md"]);
  expect(git(world, shop(world), "status", "--porcelain")).toBe("");
  expect(lastCommit(world, world.knowledge).sha, "Knowledge untouched").toBe(kBefore);
});

test("the file viewer shows a skill's files read only; paths outside the folder are 404", async ({ owner, world }) => {
  await owner.goto("/skills/private/deploy");
  await expect(owner.locator(".aside .warn-note")).toContainText("It has scripts (scripts/run.sh)");
  await owner.locator('.file-tree a[title="scripts/run.sh"]').click();
  await expect(owner).toHaveURL(/\/skills\/private\/deploy\/files\/scripts\/run\.sh$/);
  await expect(owner.locator("article")).toContainText("A script. An agent using this skill may run it; Mixtape never does.");
  await expect(owner.locator("pre.file-text")).toHaveText("#!/bin/sh\necho deploy\n");
  await expect(owner.locator("dl.facts")).toContainText("scripts/run.sh");
  await shot(owner, "viewing scripts/run.sh");
  await owner.getByRole("link", { name: "Back to the skill" }).click();
  await expect(owner).toHaveURL(/\/skills\/private\/deploy$/);

  // SKILL.md renders as markdown.
  await owner.goto("/skills/private/deploy/files/SKILL.md");
  await expect(owner.locator("article.prose")).toContainText("Run the deploy script.");

  // Nothing outside the skill's folder, however the path is written. Sent as raw paths
  // through the identity proxy: a browser would fold the dots away before sending.
  for (const p of ["../../AGENTS.md", "..%2f..%2fAGENTS.md", "%2e%2e/%2e%2e/AGENTS.md", "scripts/../../pdf-tools/SKILL.md", "no-such-file.md"]) {
    const res = await rawGet(world, `/skills/private/deploy/files/${p}`, owner);
    expect(res.status, p).toBe(404);
    expect(res.body, p).not.toContain("Global agent instructions");
  }
});

test("Delete… asks first, then removes the folder in one commit", async ({ owner, world }) => {
  await owner.goto("/skills/private/weekly-report");
  await owner.getByRole("link", { name: "Delete…" }).click();
  await expect(owner).toHaveURL(/\/skills\/confirm\?action=delete/);
  await expect(owner.locator(".confirm-list")).toContainText("skills/weekly-report");
  await shot(owner, "delete confirmation");
  await press(owner, owner.locator(".confirm-actions").getByRole("button", { name: /^Delete/ }), /\/skills(\?|$)/);
  await shot(owner, "weekly-report deleted");

  const commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Delete weekly-report in Atlas");
  expect(commit.files).toEqual(["skills/weekly-report/SKILL.md"]);
  expect(fs.existsSync(path.join(world.knowledge, "skills/weekly-report"))).toBe(false);
  expect(remoteHead(world, "Knowledge")).toBe(commit.sha);
  expect((await owner.request.get("/skills/private/weekly-report")).status()).toBe(404);
});

test("Select: turning several skills off for an agent asks first, then one commit", async ({ owner, world }) => {
  await owner.goto("/skills");
  await owner.getByRole("link", { name: "Select" }).click();
  await expect(owner).toHaveURL(/select=1/);
  await pick(owner, "alpha").check();
  await pick(owner, "beta").check();
  await owner.locator("#bulk-agent").selectOption("codex");
  await shot(owner, "two chosen for Codex");
  await owner.locator("#bulk").getByRole("button", { name: "Turn off" }).click();
  await expect(owner).toHaveURL(/\/skills\/confirm/);
  await expect(title(owner)).toHaveText("Turn 2 skills off for Codex?");
  await shot(owner, "bulk off confirmation");
  await press(owner, owner.locator(".confirm-actions").getByRole("button", { name: "Turn off" }), /\/skills(\?|$)/);

  const commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Turn 2 skills off for Codex in Atlas");
  expect(commit.files).toEqual(["atlas/placements.toml"]);
  const toml = placements(world);
  for (const n of ["alpha", "beta"]) expect(tomlTable(toml, `global.${n}`)).toMatch(/^off = \["codex"\]$/m);
  expect(tomlTable(toml, "global.gamma")).toBe("");

  // Back on needs no confirmation.
  await owner.goto("/skills?select=1");
  await pick(owner, "alpha").check();
  await pick(owner, "beta").check();
  await owner.locator("#bulk-agent").selectOption("codex");
  await press(owner, owner.locator("#bulk").getByRole("button", { name: "Turn on" }), /\/skills(\?|$)/);
  expect(lastCommit(world, world.knowledge).subject).toBe("Turn 2 skills on for Codex in Atlas");
  for (const n of ["alpha", "beta"]) expect(tomlTable(placements(world), `global.${n}`)).toBe("");
});

test("Select: moving skills into a project asks first; the project commits first", async ({ owner, world }) => {
  const kBefore = lastCommit(world, world.knowledge).sha;
  const sBefore = lastCommit(world, shop(world)).sha;
  await owner.goto("/skills?select=1");
  await pick(owner, "gamma").check();
  await owner.locator("#bulk-to").selectOption("shop");
  await owner.locator("#bulk").getByRole("button", { name: "Move" }).click();
  await expect(owner).toHaveURL(/\/skills\/confirm/);
  await expect(title(owner)).toHaveText(/^Move 1 skill to /);
  await expect(owner.locator(".confirm-list")).toContainText("gamma");
  await shot(owner, "move confirmation");
  await press(owner, owner.locator(".confirm-actions").getByRole("button", { name: /^Move/ }), /\/skills(\?|$)/);
  await shot(owner, "gamma moved");

  expect(commitsSince(world, shop(world), sBefore)).toEqual([expect.stringMatching(/^Move gamma to /)]);
  expect(commitsSince(world, world.knowledge, kBefore)).toEqual([expect.stringMatching(/^Move gamma to /)]);
  expect(filesOf(world, shop(world))).toEqual([".agents/skills/gamma/SKILL.md"]);
  expect(filesOf(world, world.knowledge)).toEqual(["skills/gamma/SKILL.md"]);
  expect(fs.existsSync(path.join(world.knowledge, "skills/gamma"))).toBe(false);
  // The destination committed first.
  const shopTime = Number(git(world, shop(world), "log", "-1", "--format=%ct"));
  const kTime = Number(git(world, world.knowledge, "log", "-1", "--format=%ct"));
  expect(shopTime).toBeLessThanOrEqual(kTime);
});

test("Select: deleting skills asks first and removes them in one commit", async ({ owner, world }) => {
  await owner.goto("/skills?select=1");
  await pick(owner, "alpha").check();
  await pick(owner, "delta").check();
  await owner.locator("#bulk").getByRole("button", { name: "Delete" }).click();
  await expect(owner).toHaveURL(/\/skills\/confirm/);
  await expect(title(owner)).toHaveText("Delete 2 skills?");
  await expect(owner.locator(".confirm-list")).toContainText("alpha");
  await expect(owner.locator(".confirm-list")).toContainText("delta");
  await shot(owner, "bulk delete confirmation");
  // Cancel first: nothing happens.
  const before = lastCommit(world, world.knowledge).sha;
  await owner.locator(".confirm-actions").getByRole("link", { name: "Cancel" }).click();
  expect(lastCommit(world, world.knowledge).sha).toBe(before);

  await owner.goto("/skills?select=1");
  await pick(owner, "alpha").check();
  await pick(owner, "delta").check();
  await owner.locator("#bulk").getByRole("button", { name: "Delete" }).click();
  await press(owner, owner.locator(".confirm-actions").getByRole("button", { name: "Delete 2 skills" }), /\/skills(\?|$)/);
  const commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Delete alpha and delta in Atlas");
  expect(commit.files.sort()).toEqual(["skills/alpha/SKILL.md", "skills/delta/SKILL.md"]);
  for (const n of ["alpha", "delta"]) expect(fs.existsSync(path.join(world.knowledge, `skills/${n}`))).toBe(false);
  expect(fs.existsSync(path.join(world.knowledge, "skills/beta/SKILL.md"))).toBe(true);
  expect(remoteHead(world, "Knowledge")).toBe(commit.sha);
});

test("Select with nothing chosen is refused in place", async ({ owner, world }) => {
  allowConsole(owner, REFUSED);
  const before = lastCommit(world, world.knowledge).sha;
  await owner.goto("/skills?select=1");
  await owner.locator("#bulk").getByRole("button", { name: "Turn off" }).click();
  await expect(owner.locator("#bulk [data-error]")).toHaveText("Pick at least one skill first.");
  await shot(owner, "nothing chosen");
  expect(lastCommit(world, world.knowledge).sha).toBe(before);
});

/** A GET through the identity proxy with the path exactly as written, with the owner's cookies. */
async function rawGet(world, p, page) {
  const cookies = (await page.context().cookies(world.url)).map((c) => `${c.name}=${c.value}`).join("; ");
  return new Promise((resolve, reject) => {
    const req = http.request({ host: "127.0.0.1", port: world.port, path: p, method: "GET", headers: { cookie: cookies } }, (res) => {
      let body = "";
      res.on("data", (c) => (body += c));
      res.on("end", () => resolve({ status: res.statusCode, body }));
    });
    req.on("error", reject);
    req.end();
  });
}
