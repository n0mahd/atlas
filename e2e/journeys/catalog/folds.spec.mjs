// Sections fold (documents/design.md, "tucking extra text behind an intentional expand"):
// In Mixtape and Outside Mixtape on Hooks, and In Mixtape on Memory, close from their header and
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

test("Hooks: In Mixtape and Outside Mixtape fold on their own and stay folded", async ({ owner }) => {
  await owner.goto("/hooks");
  const mixtape = section(owner, "In Mixtape");
  const outside = section(owner, "Outside Mixtape");
  await expectOpen(mixtape, true);
  await expectOpen(outside, true);
  await expect(mixtape.locator("details.row", { hasText: "no-rm" })).toBeVisible();

  // The title folds it; the chevron is a second, named way to the same toggle.
  await mixtape.locator(".section-toggle").click();
  await expectOpen(mixtape, false);
  await expectOpen(outside, true);
  await expect(mixtape.locator("details.row", { hasText: "no-rm" })).toBeHidden();
  await expect(mixtape.locator(".count")).toHaveText("1");
  await shot(owner, "In Mixtape folded");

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

test("Memory: In Mixtape folds, and filtering opens it again", async ({ owner }) => {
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
