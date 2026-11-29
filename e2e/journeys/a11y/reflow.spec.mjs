// Reflow (WCAG 1.4.10): at 200% zoom and at 320 CSS px wide, no screen scrolls sideways
// and no control is cut off at the edge. 200% zoom of the desktop window is the same CSS
// width as half of it; on a phone 200% would be ~206px, below the 320px WCAG floor.

import { test, expect, shot } from "../../lib/owner.mjs";
import { SCREENS, settle, screensSeed } from "../../lib/screens.mjs";

test.use({ worldOptions: { purpose: "a11y", seedWith: screensSeed } });

/** Visible controls that stick out past the left or right edge of the window. */
const clipped = (page) =>
  page.evaluate(() => {
    const out = [];
    for (const el of document.querySelectorAll("a, button, input, select, textarea, summary")) {
      const r = el.getBoundingClientRect();
      // checkVisibility() is false inside a closed <details>: Chromium still lays that
      // content out when asked for its box, but nobody can see or reach it.
      if (!r.width || !r.height || getComputedStyle(el).visibility === "hidden" || !el.checkVisibility()) continue;
      if (el.closest(".sr, .skip")) continue;
      if (r.left < -1 || r.right > innerWidth + 1)
        out.push(`${el.closest(".rail") ? "nav " : ""}${el.tagName.toLowerCase()} "${(el.getAttribute("aria-label") || el.textContent).trim().slice(0, 40)}" at ${Math.round(r.left)}–${Math.round(r.right)} of ${innerWidth}`);
    }
    return out;
  });

const sideways = (page) =>
  page.evaluate(() => ({ scroll: document.documentElement.scrollWidth, client: document.documentElement.clientWidth }));

for (const zoom of ["200%", "320px"]) {
  test(`reflow at ${zoom}`, async ({ owner }, info) => {
    const full = info.project.use.viewport;
    test.skip(zoom === "200%" && info.project.name === "phone", "200% of a phone is ~206px, below the 320px WCAG reflow floor; covered by the 320px test");
    const width = zoom === "200%" ? Math.floor(full.width / 2) : 320;
    await owner.setViewportSize({ width, height: zoom === "200%" ? Math.floor(full.height / 2) : 640 });
    const problems = [];
    try {
      for (const screen of SCREENS) {
        await owner.goto(screen.path);
        await settle(owner);
        await shot(owner, `${screen.name} at ${zoom}`);
        const { scroll, client } = await sideways(owner);
        if (scroll > client) problems.push(`${screen.path}: page scrolls sideways (${scroll} > ${client})`);
        // The top bar scrolls on its own; "the top bar shows every section" covers it.
        for (const c of await clipped(owner)) if (!c.startsWith("nav ")) problems.push(`${screen.path}: ${c}`);
        // A machine's Remove confirmation opens in place; it has to fit too.
        const remove = owner.locator("section.ledger details.confirm-remove > summary").first();
        if (await remove.count()) {
          await remove.click();
          await expect(owner.locator("section.ledger details.confirm-remove[open] .confirm-box button")).toBeVisible();
          await shot(owner, `${screen.name} remove asked at ${zoom}`);
          for (const c of await clipped(owner)) if (!c.startsWith("nav ")) problems.push(`${screen.path} (Remove asked): ${c}`);
        }
      }
    } finally {
      await owner.setViewportSize(full);
    }
    expect(problems).toEqual([]);
  });
}

test("the top bar shows every section at 320px", async ({ owner }, info) => {
  const full = info.project.use.viewport;
  await owner.setViewportSize({ width: 320, height: 640 });
  try {
    await owner.goto("/skills");
    await settle(owner);
    await shot(owner, "top bar at 320px");
    const cut = (await clipped(owner)).filter((c) => c.startsWith("nav "));
    expect(cut).toEqual([]);
  } finally {
    await owner.setViewportSize(full);
  }
});
