// Tidy up's three-way choice for a skill that is both in a project and in Global
// (documents/skills.md, "Bringing things in"): Keep in <project> deletes Global's copy,
// Keep in Global deletes the project's copy, Keep both (the default) changes nothing.
// Each run is one commit per repo it touches. Outside skills and .claude/skills moves are
// covered by import.spec.mjs.
//
// Seed: shop holds copies of Global's pdf-tools (identical), deploy (different) and the
// public review (identical).

import fs from "node:fs";
import path from "node:path";
import { test, expect, shot } from "../../lib/owner.mjs";
import { lastCommit } from "../../lib/catalog.mjs";
import { commitSeed, commitsSince, clean, placements, press, skillMd, write } from "../../lib/library.mjs";

const shopOf = (world) => path.join(world.projectsDir, "shop");

test.use({
  worldOptions: {
    tag: "tidy",
    seedWith: (world) => {
      const shop = shopOf(world);
      for (const name of ["pdf-tools", "deploy"])
        fs.cpSync(path.join(world.knowledge, "skills", name), path.join(shop, ".agents/skills", name), { recursive: true });
      write(path.join(shop, ".agents/skills/deploy/SKILL.md"), skillMd("deploy", "Ship the app to production", "Shop: deploy only on Tuesdays."));
      fs.cpSync(path.join(world.publicSkills, "review"), path.join(shop, ".agents/skills/review"), { recursive: true });
      commitSeed(world, shop, "Copies of Global skills");
    },
  },
});
test.describe.configure({ mode: "serial" });

const choice = (page, name) => page.locator("fieldset.choice-row", { has: page.locator(".row-name", { hasText: new RegExp(`^${name}$`) }) });
const heads = (world) => ({
  knowledge: lastCommit(world, world.knowledge).sha,
  skills: lastCommit(world, world.publicSkills).sha,
  shop: lastCommit(world, shopOf(world)).sha,
});

test("each copy offers Keep in shop, Keep in Global and Keep both, Keep both chosen", async ({ owner }) => {
  await owner.goto("/skills");
  const offer = owner.locator(".tidy-offer");
  await expect(offer).toContainText("3 project skills");
  await offer.getByRole("link", { name: "Tidy up" }).click();
  await expect(owner).toHaveURL(/\/skills\/tidy$/);
  await expect(owner.locator("header.masthead h1")).toHaveText("Tidy up");
  for (const name of ["pdf-tools", "deploy", "review"]) {
    const row = choice(owner, name);
    await expect(row.getByRole("radio")).toHaveCount(3);
    await expect(row.getByLabel("Keep in shop")).not.toBeChecked();
    await expect(row.getByLabel("Keep in Global")).not.toBeChecked();
    await expect(row.getByLabel("Keep both")).toBeChecked();
  }
  await expect(choice(owner, "pdf-tools").locator(".row-desc")).toHaveText("In both Global and shop · identical");
  await expect(choice(owner, "deploy").locator(".row-desc")).toHaveText("In both Global and shop · copies differ");
  await shot(owner, "tidy up choices");
});

test("Keep in shop deletes Global's copy and keeps the project's", async ({ owner, world }) => {
  const before = heads(world);
  await owner.goto("/skills/tidy");
  await choice(owner, "pdf-tools").getByLabel("Keep in shop").check();
  await choice(owner, "review").getByLabel("Keep in shop").check();
  // deploy stays on Keep both.
  await shot(owner, "keep pdf-tools and review in shop");
  await press(owner, owner.getByRole("button", { name: "Tidy up", exact: true }), /\/skills\/tidy\?.*sent=1/);
  await expect(owner.locator(".flash")).toHaveText("Tidied");
  await shot(owner, "tidied: kept in shop");

  // Knowledge: Global's pdf-tools removed (and both dropped copies forgotten), one commit.
  const k = commitsSince(world, world.knowledge, before.knowledge);
  expect(k).toEqual([expect.stringMatching(/^Tidy up: remove 1 duplicate from Global, forget 2 dropped copies$/)]);
  expect(fs.existsSync(path.join(world.knowledge, "skills/pdf-tools"))).toBe(false);
  expect(fs.existsSync(path.join(world.knowledge, "skills/deploy/SKILL.md")), "Keep both left deploy").toBe(true);
  // Public skills: review removed, one commit.
  expect(commitsSince(world, world.publicSkills, before.skills)).toEqual(["Tidy up: remove 1 duplicate from public skills"]);
  expect(fs.existsSync(path.join(world.publicSkills, "review"))).toBe(false);
  // The project keeps every copy and gets no commit.
  expect(commitsSince(world, shopOf(world), before.shop)).toEqual([]);
  for (const name of ["pdf-tools", "review", "deploy"])
    expect(fs.existsSync(path.join(shopOf(world), ".agents/skills", name, "SKILL.md")), `shop keeps ${name}`).toBe(true);
  expect(clean(world, world.knowledge)).toBe(true);
  expect(clean(world, world.publicSkills)).toBe(true);

  // Only deploy is left to tidy.
  await expect(choice(owner, "pdf-tools")).toHaveCount(0);
  await expect(choice(owner, "review")).toHaveCount(0);
  await expect(choice(owner, "deploy")).toHaveCount(1);
});

test("Keep in Global deletes the project's copy and keeps Global's", async ({ owner, world }) => {
  const before = heads(world);
  await owner.goto("/skills/tidy");
  await choice(owner, "deploy").getByLabel("Keep in Global").check();
  // Only the project's repo changes, and a project change isn't an update to send.
  await press(owner, owner.getByRole("button", { name: "Tidy up", exact: true }), /\/skills\/tidy\?saved=[0-9a-f]+$/);
  await expect(owner.locator(".flash")).toHaveText("Tidied and committed.");
  await shot(owner, "tidied: kept in Global");

  expect(commitsSince(world, shopOf(world), before.shop)).toEqual(["Tidy up shop: drop 1 copy also in Global"]);
  expect(fs.existsSync(path.join(shopOf(world), ".agents/skills/deploy"))).toBe(false);
  expect(lastCommit(world, shopOf(world)).files.sort()).toEqual([".agents/skills/deploy/SKILL.md", ".agents/skills/deploy/scripts/run.sh"]);
  // Global's deploy stays, and the project copy had no placement to forget.
  expect(commitsSince(world, world.knowledge, before.knowledge)).toEqual([]);
  expect(fs.existsSync(path.join(world.knowledge, "skills/deploy/SKILL.md"))).toBe(true);
  expect(placements(world)).not.toContain("shop.deploy");
  expect(commitsSince(world, world.publicSkills, before.skills)).toEqual([]);
  expect(clean(world, shopOf(world))).toBe(true);

  await expect(owner.locator("p.empty")).toContainText("Nothing to tidy");
});
