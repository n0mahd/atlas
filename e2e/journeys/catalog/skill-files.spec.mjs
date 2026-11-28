// A skill's other files: add one, edit it, rename a script, delete a file, and a refused
// path. Each change is one commit in Knowledge, sent with the same passkey tap.
//
// The world is shared with the other catalog journeys, which count the seeded skills, so
// this one works on a skill of its own and removes it again.

import fs from "node:fs";
import path from "node:path";
import { test, expect, shot, allowConsole } from "../../lib/owner.mjs";
import { git } from "../../lib/world.mjs";
import { SNAPSHOT_TTL_MS, atHead, handCommit, handEdit, lastCommit, saveText } from "../../lib/catalog.mjs";

const NAME = "files-kit";
const DIR = `skills/${NAME}`;
const REFUSED = /status of 409 \(Conflict\)/;

function seedSkill(world) {
  handEdit(
    path.join(world.knowledge, DIR, "SKILL.md"),
    `---\nname: ${NAME}\ndescription: Keeps helper files\n---\n# ${NAME}\n\nUse the helper script.\n`,
  );
  const run = path.join(world.knowledge, DIR, "scripts/run.sh");
  handEdit(run, "#!/bin/sh\necho kit\n");
  fs.chmodSync(run, 0o755);
  handCommit(world, world.knowledge, `Add ${NAME} by hand`, DIR);
}

function removeSkill(world) {
  if (!fs.existsSync(path.join(world.knowledge, DIR))) return;
  git(world, world.knowledge, "rm", "-rq", "--", DIR);
  git(world, world.knowledge, "commit", "-q", "-m", `Remove ${NAME} by hand`);
}

/** Presses a button and waits for the page it leads to. */
async function press(page, name) {
  await Promise.all([page.waitForNavigation({ waitUntil: "load" }), page.getByRole("button", { name, exact: true }).click()]);
}

test("a skill's other files can be added, edited, renamed and deleted", async ({ owner, world }) => {
  seedSkill(world);
  try {
    await owner.waitForTimeout(SNAPSHOT_TTL_MS);
    await owner.goto(`/skills/private/${NAME}`);
    await expect(owner.locator(".file-tree")).toContainText("scripts/run.sh");
    await expect(owner.locator(".marginalia.warn-note").first()).toContainText("It has scripts (scripts/run.sh)");
    await shot(owner, "file list with actions");

    // Add: a path and text, then a confirmation.
    await owner.getByRole("link", { name: "Add a file…" }).click();
    await expect(owner.locator("header.masthead h1")).toHaveText(`Add a file to ${NAME}`);
    await owner.getByLabel("Path in the skill").fill("references/usage.md");
    await owner.getByLabel("Text").fill("# Usage\n\nRun it once.");
    await shot(owner, "add a file");
    await press(owner, "Next");
    await expect(owner.locator(".confirm-list")).toContainText(`Add ~/Knowledge/${DIR}/references/usage.md`);
    await expect(owner.locator(".confirm-list")).toContainText("not executable");
    await shot(owner, "add confirmation");
    await press(owner, "Add file");
    await expect(owner).toHaveURL(new RegExp(`/skills/private/${NAME}\\?saved=[0-9a-f]+.*sent=1`));
    let commit = lastCommit(world, world.knowledge);
    expect(commit.subject).toBe(`Add ${NAME}/references/usage.md in Atlas`);
    expect(commit.files).toEqual([`${DIR}/references/usage.md`]);
    expect(atHead(world, world.knowledge, `${DIR}/references/usage.md`)).toBe("# Usage\n\nRun it once.");

    // Edit it from its page.
    await owner.getByRole("link", { name: "references/usage.md" }).click();
    await owner.getByRole("link", { name: "Edit", exact: true }).click();
    await expect(owner.getByLabel("File text")).toHaveValue(/Run it once\./);
    await shot(owner, "editing a file");
    await saveText(owner, "# Usage\n\nRun it twice.\n");
    await expect(owner.locator(".flash")).toHaveText("Saved · on your machines within a minute");
    commit = lastCommit(world, world.knowledge);
    expect(commit.subject).toBe(`Edit ${NAME}/references/usage.md in Atlas`);
    expect(commit.files).toEqual([`${DIR}/references/usage.md`]);

    // Rename the script: it stays executable.
    await owner.getByRole("link", { name: "scripts/run.sh" }).click();
    await owner.getByRole("link", { name: "Rename…" }).click();
    await owner.getByLabel("New path in the skill").fill("bin/run.sh");
    await shot(owner, "rename a file");
    await press(owner, "Next");
    await expect(owner.locator(".confirm-list")).toContainText("It stays executable.");
    await shot(owner, "rename confirmation");
    await press(owner, "Rename");
    commit = lastCommit(world, world.knowledge);
    expect(commit.subject).toBe(`Rename ${NAME}/scripts/run.sh to bin/run.sh in Atlas`);
    expect(git(world, world.knowledge, "ls-files", "-s", `${DIR}/bin/run.sh`)).toMatch(/^100755 /);
    await expect(owner.locator(".file-tree")).toContainText("bin/run.sh");

    // Delete the notes.
    await owner.getByRole("link", { name: "references/usage.md" }).click();
    await owner.getByRole("link", { name: "Delete…" }).click();
    await expect(owner.locator(".confirm-list")).toContainText(`Delete ~/Knowledge/${DIR}/references/usage.md`);
    await shot(owner, "delete confirmation");
    await press(owner, "Delete file");
    commit = lastCommit(world, world.knowledge);
    expect(commit.subject).toBe(`Delete ${NAME}/references/usage.md in Atlas`);
    expect(fs.existsSync(path.join(world.knowledge, DIR, "references"))).toBe(false);

    // A path out of the skill is refused in place, and nothing is committed.
    allowConsole(owner, REFUSED);
    const before = lastCommit(world, world.knowledge).sha;
    await owner.goto(`/skills/private/${NAME}/add`);
    await owner.getByLabel("Path in the skill").fill("../escape.md");
    await owner.getByLabel("Text").fill("nope");
    await press(owner, "Next");
    await expect(owner.getByRole("alert")).toContainText("isn't a file name Atlas accepts");
    await expect(owner.getByLabel("Path in the skill")).toHaveValue("../escape.md");
    await shot(owner, "refused path");
    expect(lastCommit(world, world.knowledge).sha).toBe(before);
    expect(fs.existsSync(path.join(world.knowledge, "skills/escape.md"))).toBe(false);

    // SKILL.md can't be deleted: the page says so and offers no button.
    await owner.goto(`/skills/private/${NAME}/delete/SKILL.md`);
    await expect(owner.getByRole("alert")).toContainText("SKILL.md can't be renamed or deleted");
    await expect(owner.getByRole("button", { name: "Delete file" })).toHaveCount(0);
  } finally {
    removeSkill(world);
    await owner.waitForTimeout(SNAPSHOT_TTL_MS);
  }
});
