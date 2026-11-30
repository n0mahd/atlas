// Sections fold (documents/design.md, "tucking extra text behind an intentional expand"):
// In Atlas and Outside Atlas on Hooks, and In Atlas on Memory, close from their header and
// stay closed for the rest of the visit (sessionStorage), each on its own; a filter opens
// them again so a match is never hidden.

import { test, expect, shot } from "../../lib/owner.mjs";

test.use({ worldOptions: { tag: "folds" } });

const section = (page, name) => page.locator("section.section", { has: page.locator("h2", { hasText: name }) });
const toggles = (s) => s.locator(":scope > .section-head [data-fold-toggle]");
const body = (s) => s.locator(":scope > .section-body");

async function expectOpen(s, open) {
  await expect(body(s)).toBeVisible({ visible: open });
  for (const t of await toggles(s).all()) await expect(t).toHaveAttribute("aria-expanded", String(open));
}

// The owner's page is shared by every journey on this worker: leave nothing folded.
test.afterEach(async ({ owner }) => {
  await owner.evaluate(() => sessionStorage.clear());
});

test("Hooks: In Atlas and Outside Atlas fold on their own and stay folded", async ({ owner }) => {
  await owner.goto("/hooks");
  const atlas = section(owner, "In Mixtape");
  const outside = section(owner, "Outside Mixtape");
  await expectOpen(atlas, true);
  await expectOpen(outside, true);
  await expect(atlas.locator("details.row", { hasText: "no-rm" })).toBeVisible();

  // The title folds it; the chevron is a second, named way to the same toggle.
  await atlas.locator(".section-toggle").click();
  await expectOpen(atlas, false);
  await expectOpen(outside, true);
  await expect(atlas.locator("details.row", { hasText: "no-rm" })).toBeHidden();
  await expect(atlas.locator(".count")).toHaveText("1");
  await shot(owner, "In Atlas folded");

  await outside.getByRole("button", { name: "Collapse or expand Outside Mixtape" }).click();
  await expectOpen(outside, false);
  await owner.reload();
  await expectOpen(section(owner, "In Mixtape"), false);
  await expectOpen(section(owner, "Outside Mixtape"), false);
  await shot(owner, "both folded after a reload");

  await section(owner, "In Mixtape").getByRole("button", { name: "Collapse or expand In Mixtape" }).click();
  await expectOpen(section(owner, "In Mixtape"), true);
  await expectOpen(section(owner, "Outside Mixtape"), false);
  await owner.goto("/");
  await owner.goto("/hooks");
  await expectOpen(section(owner, "In Mixtape"), true);
  await expectOpen(section(owner, "Outside Mixtape"), false);
});

test("Memory: In Atlas folds, and filtering opens it again", async ({ owner }) => {
  await owner.goto("/memory");
  const notes = section(owner, "In Mixtape");
  await expectOpen(notes, true);
  await notes.locator(".section-toggle").click();
  await expectOpen(notes, false);
  await expect(notes.locator(".row-name", { hasText: "verify-outcomes" })).toBeHidden();
  await owner.reload();
  await expectOpen(section(owner, "In Mixtape"), false);
  await shot(owner, "memory folded");

  // A filter swaps the list in place; the section opens so the match shows.
  await owner.getByLabel("Filter memory").fill("verify");
  await expect(owner).toHaveURL(/[?&]q=verify/);
  await expectOpen(section(owner, "In Mixtape"), true);
  await expect(section(owner, "In Mixtape").locator(".row-name")).toHaveText(["verify-outcomes"]);
  await shot(owner, "filter opens it");
});
