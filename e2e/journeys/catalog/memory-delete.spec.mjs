// Deleting memory notes: one from its page ("Delete note"), or several from the list's
// Select mode, which first shows a confirm page naming exactly the chosen notes. Each
// delete is one commit in Knowledge, sent with the passkey tap; the other notes stay.
//
// Seed: the usual three notes plus four scratch notes to delete.

import fs from "node:fs";
import path from "node:path";
import { test, expect, shot } from "../../lib/owner.mjs";
import { lastCommit } from "../../lib/catalog.mjs";
import { commitSeed, commitsSince, press, remoteHead, write } from "../../lib/library.mjs";

const SCRATCH = ["scratch-a", "scratch-b", "scratch-c", "scratch-d"];
const note = (name) =>
  `---\nname: ${name}\ndescription: A note made to be deleted (${name})\nmetadata:\n  type: project\n  host: all\n---\nNothing to keep.\n`;

test.use({
  worldOptions: {
    tag: "memory-delete",
    seedWith: (world) => {
      for (const n of SCRATCH) write(path.join(world.knowledge, "memory", `${n}.md`), note(n));
      commitSeed(world, world.knowledge, "Scratch notes");
    },
  },
});
test.describe.configure({ mode: "serial" });

const names = (page) => page.locator("#in-mixtape .row-name");
const onDisk = (world, n) => fs.existsSync(path.join(world.knowledge, "memory", `${n}.md`));

test("Delete note on a note's page removes it in one commit", async ({ owner, world }) => {
  const before = lastCommit(world, world.knowledge).sha;
  await owner.goto("/memory/scratch-a");
  const remove = owner.locator("aside details.confirm-remove");
  await remove.locator("summary", { hasText: "Delete note" }).click();
  await expect(remove.locator(".confirm-text")).toContainText("Delete scratch-a?");
  await shot(owner, "delete note asked");
  await press(owner, remove.getByRole("button", { name: "Delete", exact: true }), /\/memory\?.*sent=1/);
  await expect(owner.locator(".flash")).toHaveText("Saved");
  await expect(names(owner)).not.toContainText(["scratch-a"]);
  await shot(owner, "scratch-a gone from the list");

  const commit = lastCommit(world, world.knowledge);
  expect(commit.sha).not.toBe(before);
  expect(commit.subject).toBe("Delete memory scratch-a in Mixtape");
  expect(commit.files).toEqual(["memory/scratch-a.md"]);
  expect(onDisk(world, "scratch-a")).toBe(false);
  expect(remoteHead(world, "Knowledge"), "the change was sent").toBe(commit.sha);
  expect((await owner.request.get("/memory/scratch-a")).status()).toBe(404);
});

test("Select, pick two, Delete: the confirm page lists exactly those, then one commit", async ({ owner, world }) => {
  const before = lastCommit(world, world.knowledge).sha;
  await owner.goto("/memory");
  await owner.locator(".toolbar").getByRole("link", { name: "Select" }).click();
  await expect(owner).toHaveURL(/[?&]select=1/);
  const bar = owner.locator("form#bulk");
  await expect(bar.locator("[data-select-count]")).toHaveText("0 selected");
  await shot(owner, "select mode");

  // Select all ticks every note and turns into Clear.
  await bar.getByRole("button", { name: "Select all" }).click();
  const total = await owner.locator("input.pick-box").count();
  await expect(bar.locator("[data-select-count]")).toHaveText(`${total} selected`);
  await bar.getByRole("button", { name: "Clear" }).click();
  await expect(bar.locator("[data-select-count]")).toHaveText("0 selected");

  await owner.getByRole("checkbox", { name: "Choose scratch-b" }).check();
  await owner.getByRole("checkbox", { name: "Choose scratch-c" }).check();
  await expect(bar.locator("[data-select-count]")).toHaveText("2 selected");
  await shot(owner, "two notes chosen");

  await press(owner, bar.getByRole("button", { name: "Delete", exact: true }), /\/memory\/confirm\?/);
  await expect(owner.locator("header.masthead h1")).toHaveText("Delete 2 notes?");
  const listed = owner.locator("ul.confirm-list li strong");
  await expect.poll(async () => (await listed.allInnerTexts()).sort()).toEqual(["scratch-b", "scratch-c"]);
  await expect(owner.locator("ul.confirm-list")).toContainText("memory/scratch-b.md");
  await shot(owner, "confirm page");
  // Nothing is deleted until the owner confirms.
  expect(lastCommit(world, world.knowledge).sha).toBe(before);
  expect(onDisk(world, "scratch-b")).toBe(true);

  await press(owner, owner.getByRole("button", { name: "Delete 2 notes" }), /\/memory\?.*sent=1/);
  await expect(owner.locator(".flash")).toHaveText("Saved");
  await shot(owner, "two notes deleted");

  expect(commitsSince(world, world.knowledge, before)).toEqual(["Delete 2 memory notes in Mixtape"]);
  const commit = lastCommit(world, world.knowledge);
  expect(commit.files.sort()).toEqual(["memory/scratch-b.md", "memory/scratch-c.md"]);
  expect(onDisk(world, "scratch-b")).toBe(false);
  expect(onDisk(world, "scratch-c")).toBe(false);
  for (const kept of ["scratch-d", "user-tz", "verify-outcomes"]) expect(onDisk(world, kept), `${kept} kept`).toBe(true);
  expect(fs.existsSync(path.join(world.knowledge, "memory/hosts/laptop/disk.md")), "disk kept").toBe(true);
  expect(remoteHead(world, "Knowledge"), "the change was sent").toBe(commit.sha);
  await expect.poll(async () => (await names(owner).allInnerTexts()).sort()).toEqual(["disk", "scratch-d", "user-tz", "verify-outcomes"]);
});

test("Cancel on the confirm page deletes nothing", async ({ owner, world }) => {
  const before = lastCommit(world, world.knowledge).sha;
  await owner.goto("/memory?select=1");
  await owner.getByRole("checkbox", { name: "Choose scratch-d" }).check();
  await press(owner, owner.locator("form#bulk").getByRole("button", { name: "Delete", exact: true }), /\/memory\/confirm\?/);
  await expect(owner.locator("header.masthead h1")).toHaveText("Delete 1 note?");
  await owner.getByRole("link", { name: "Cancel" }).click();
  await expect(owner).toHaveURL(/\/memory(\?|$)/);
  expect(lastCommit(world, world.knowledge).sha).toBe(before);
  expect(onDisk(world, "scratch-d")).toBe(true);
});
