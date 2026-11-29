// Accessibility: axe-core on every screen in the light and dark themes, at 1280 CSS px
// (desktop) and at 390 and 320 CSS px (phone). Serious and critical violations fail;
// lesser ones are attached to the report for reading.

import AxeBuilder from "@axe-core/playwright";
import { test, expect, shot } from "../../lib/owner.mjs";
import { SCHEMES, SCREENS, settle, strangerPage, screensSeed } from "../../lib/screens.mjs";

test.use({ worldOptions: { purpose: "a11y", seedWith: screensSeed } });

// Known product bugs, by axe rule and the elements it flags. When every serious or critical
// violation on a screen is one of these, the test is marked as an expected failure with
// the bug annotated; any other violation fails it outright. The assertion never changes.
const KNOWN = [
  {
    rule: "label-content-name-mismatch",
    target: /button\[value="(on|off)"\]/,
    bug: "Skills list section and group buttons show \"All on\" / \"All off\" but are named \"Turn every skill in Global on\" (aria-label), so voice users can't say what they see (WCAG 2.5.3). skills.html form.switches.",
  },
  {
    rule: "label-content-name-mismatch",
    target: /\.foot-link/,
    bug: "Rail footer link shows \"Signed in\" but is named \"Settings and passkeys\" (aria-label), so voice users can't say what they see (WCAG 2.5.3). base.html .foot-link.",
  },
  {
    rule: "color-contrast",
    target: /\.num\b/,
    bug: "Gilt numerals fail text contrast: #9A7632 on limestone is 3.48:1 (section and tile numerals), and the active nav numeral #B08A3E on #ECEAE3 is 2.66:1 (needs 4.5:1). atlas.css .num / .nav a.active.",
  },
  {
    rule: "color-contrast",
    target: /\.active > \.label/,
    bug: "The MCP nav item (data-later, --rail-muted #9C988C) keeps its muted colour when active, on the #ECEAE3 active background: 2.39:1. atlas.css .nav a[data-later].",
  },
  {
    rule: "list",
    target: /\.agent-states/,
    bug: "ul.agent-states holds <li role=\"img\">, which strips the list items, so the list has no items for screen readers. skill.html / instruction.html.",
  },
];

/** Serious and critical violations on the page as it is now; all of them go in the report. */
async function audit(page, label) {
  const result = await new AxeBuilder({ page }).analyze();
  await test.info().attach(`axe ${label}`, {
    body: JSON.stringify(result.violations, null, 2),
    contentType: "application/json",
  });
  const found = [];
  for (const v of result.violations.filter((v) => v.impact === "serious" || v.impact === "critical"))
    for (const n of v.nodes) found.push({ rule: v.id, target: n.target.join(" "), text: `${label}: ${v.impact} ${v.id}: ${v.help} — ${n.target.join(" ")}` });
  return found;
}

/**
 * Fails on any violation found at any width. When every one is a KNOWN bug, the test is
 * marked as an expected failure with the bugs annotated, so it flips the day they're fixed.
 */
function verdict(found) {
  const bugs = new Set();
  const unknown = found.filter((f) => {
    const k = KNOWN.find((b) => b.rule === f.rule && b.target.test(f.target));
    if (k) bugs.add(k.bug);
    return !k;
  });
  if (found.length && !unknown.length) {
    for (const description of bugs) test.info().annotations.push({ type: "bug", description });
    test.fail();
  }
  expect(found.map((f) => f.text)).toEqual([]);
}

/** The CSS widths each project audits at. */
const WIDTHS = { desktop: [1280], phone: [390, 320] };

for (const scheme of SCHEMES) {
  for (const screen of SCREENS) {
    const key = `${screen.name} (${scheme})`;
    test(`axe: ${key}`, async ({ owner }, info) => {
      const full = info.project.use.viewport;
      const found = [];
      try {
        await owner.emulateMedia({ colorScheme: scheme });
        for (const width of WIDTHS[info.project.name]) {
          await owner.setViewportSize({ width, height: full.height });
          await owner.goto(screen.path);
          await settle(owner);
          await shot(owner, `${key} at ${width}px`);
          found.push(...(await audit(owner, `${key} at ${width}px`)));
        }
      } finally {
        await owner.setViewportSize(full);
      }
      verdict(found);
    });
  }

  test(`axe: sign-in (${scheme})`, async ({ owner, browser, world }, info) => {
    const s = await strangerPage(browser, world, info);
    try {
      await s.page.emulateMedia({ colorScheme: scheme });
      const found = [];
      for (const width of WIDTHS[info.project.name]) {
        await s.page.setViewportSize({ width, height: info.project.use.viewport.height });
        await s.page.goto("/signin");
        await settle(s.page);
        await shot(s.page, `sign-in (${scheme}) at ${width}px`);
        found.push(...(await audit(s.page, `sign-in (${scheme}) at ${width}px`)));
      }
      verdict(found);
    } finally {
      await s.context.close();
    }
  });
}
