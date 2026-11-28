// Who gets a skill (documents/skills.md, "Where each skill goes"): the per-agent switches
// and "Use in…" on a skill's page. Each change is one commit of atlas/placements.toml in
// Knowledge (sent with a passkey tap), except "This project only", which moves the folder.
// What atlasd does with the file is distribute/placements.spec.mjs.
//
// Seed: Claude Code, Codex and Pi set up on the hub's machine (switches show only for
// agents set up there) and a second project, notes.

import fs from "node:fs";
import path from "node:path";
import { test, expect, shot } from "../../lib/owner.mjs";
import { lastCommit } from "../../lib/catalog.mjs";
import { addProject, agentsOnHub, filesOf, flash, placements, press, remoteHead, tomlTable } from "../../lib/library.mjs";

test.use({
  worldOptions: {
    tag: "switches",
    seedWith: (world) => {
      agentsOnHub(world, ".claude", ".codex", ".pi/agent");
      addProject(world, "notes", { "AGENTS.md": "# Notes\n" });
    },
  },
});
test.describe.configure({ mode: "serial" });

const sw = (page, agent, skill) => page.getByRole("switch", { name: `${agent} uses ${skill}` });
const all = (page, skill) => page.locator(".aside").getByRole("switch", { name: `Every agent uses ${skill}` });

test("a per-agent switch turns a skill off and back on for that agent, one commit each", async ({ owner, world }) => {
  await owner.goto("/skills/private/pdf-tools");
  for (const agent of ["Claude", "Codex", "Pi"]) await expect(sw(owner, agent, "pdf-tools")).toHaveAttribute("aria-checked", "true");
  await expect(all(owner, "pdf-tools")).toHaveAttribute("aria-checked", "true");
  await shot(owner, "every agent has pdf-tools");

  await press(owner, sw(owner, "Codex", "pdf-tools"), /\/skills\/private\/pdf-tools\?.*turned=off.*agent=codex/);
  await expect(flash(owner)).toContainText("Turned off for Codex");
  await expect(sw(owner, "Codex", "pdf-tools")).toHaveAttribute("aria-checked", "false");
  await expect(sw(owner, "Claude", "pdf-tools")).toHaveAttribute("aria-checked", "true");
  await shot(owner, "Codex switched off");

  let commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Turn pdf-tools off for Codex in Atlas");
  expect(commit.files).toEqual(["atlas/placements.toml"]);
  expect(tomlTable(placements(world), "global.pdf-tools")).toMatch(/^off = \["codex"\]$/m);
  expect(remoteHead(world, "Knowledge"), "the change was sent").toBe(commit.sha);

  await press(owner, sw(owner, "Codex", "pdf-tools"), /turned=on.*agent=codex/);
  await expect(flash(owner)).toContainText("Turned on for Codex");
  await expect(sw(owner, "Codex", "pdf-tools")).toHaveAttribute("aria-checked", "true");
  commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Turn pdf-tools on for Codex in Atlas");
  expect(tomlTable(placements(world), "global.pdf-tools"), "no exception left").toBe("");
});

test("turning every agent off asks first; Cancel changes nothing", async ({ owner, world }) => {
  const before = lastCommit(world, world.knowledge).sha;
  await owner.goto("/skills/private/deploy");
  await all(owner, "deploy").click();
  await expect(owner.locator("header.masthead h1")).toHaveText("Turn deploy off?");
  await expect(owner.locator(".place-step")).toContainText("This turns deploy off for");
  await shot(owner, "all off asks first");
  await owner.getByRole("link", { name: "Cancel" }).click();
  await expect(owner).toHaveURL(/\/skills\/private\/deploy(\?scope=global)?$/);
  expect(lastCommit(world, world.knowledge).sha, "Cancel commits nothing").toBe(before);

  await all(owner, "deploy").click();
  await press(owner, owner.getByRole("button", { name: "Turn off" }), /\/skills\/private\/deploy\?.*turned=off.*agent=all/);
  await expect(flash(owner)).toContainText("Turned off for every agent");
  for (const agent of ["Claude", "Codex", "Pi"]) await expect(sw(owner, agent, "deploy")).toHaveAttribute("aria-checked", "false");
  await shot(owner, "deploy off for every agent");
  const commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Turn deploy off for every agent in Atlas");
  expect(commit.files).toEqual(["atlas/placements.toml"]);
  const off = tomlTable(placements(world), "global.deploy");
  for (const id of ["claude-code", "codex", "pi"]) expect(off).toContain(`"${id}"`);

  // Back on for every agent needs no confirmation.
  await press(owner, all(owner, "deploy"), /turned=on.*agent=all/);
  await expect(all(owner, "deploy")).toHaveAttribute("aria-checked", "true");
  expect(lastCommit(world, world.knowledge).subject).toBe("Turn deploy on for every agent in Atlas");
  expect(tomlTable(placements(world), "global.deploy")).toBe("");
});

test("Use in… only these projects records them; Globally takes it back", async ({ owner, world }) => {
  await owner.goto("/skills/private/deploy");
  await owner.getByText("Use in…").click();
  const form = owner.locator("form.use-form");
  await form.getByLabel("Only these projects").check();
  await form.getByRole("checkbox", { name: "notes" }).check();
  await shot(owner, "use in: only notes");
  await press(owner, form.getByRole("button", { name: "Apply" }), /\/skills\/private\/deploy\?.*used=only/);
  await expect(flash(owner)).toContainText("Now used only in the projects you chose");
  await shot(owner, "deploy only in notes");
  let commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Use deploy only in notes in Atlas");
  expect(commit.files).toEqual(["atlas/placements.toml"]);
  expect(tomlTable(placements(world), "global.deploy")).toMatch(/^only-projects = \["notes"\]$/m);

  await owner.getByText("Use in…").click();
  await expect(form.getByLabel("Only these projects")).toBeChecked();
  await form.getByLabel("Globally").check();
  await press(owner, form.getByRole("button", { name: "Apply" }), /used=global/);
  await expect(flash(owner)).toContainText("Now used globally");
  commit = lastCommit(world, world.knowledge);
  expect(commit.subject).toBe("Use deploy globally in Atlas");
  expect(tomlTable(placements(world), "global.deploy")).toBe("");
});

test("Use in… one project only moves the skill's folder into that project", async ({ owner, world }) => {
  const shop = path.join(world.projectsDir, "shop");
  const kBefore = lastCommit(world, world.knowledge).sha;
  const shopBefore = lastCommit(world, shop).sha;
  await owner.goto("/skills/private/pdf-tools");
  await owner.getByText("Use in…").click();
  const form = owner.locator("form.use-form");
  await form.getByLabel("One project only").check();
  await form.getByLabel("Which project").selectOption("shop");
  await press(owner, form.getByRole("button", { name: "Apply" }), /\/skills\/shop\/pdf-tools\?.*used=project/);
  await expect(flash(owner)).toContainText("Moved into the project");
  await expect(owner.locator("dl.facts")).toContainText("The shop repo");
  await shot(owner, "pdf-tools moved into shop");

  // One commit in each repo: the folder leaves Knowledge and arrives in shop.
  expect(lastCommit(world, world.knowledge).sha).not.toBe(kBefore);
  expect(lastCommit(world, shop).sha).not.toBe(shopBefore);
  expect(filesOf(world, shop)).toEqual([".agents/skills/pdf-tools/SKILL.md"]);
  expect(filesOf(world, world.knowledge)).toContain("skills/pdf-tools/SKILL.md");
  expect(fs.existsSync(path.join(world.knowledge, "skills/pdf-tools"))).toBe(false);
  expect(fs.readFileSync(path.join(shop, ".agents/skills/pdf-tools/SKILL.md"), "utf8")).toContain("name: pdf-tools");
});
