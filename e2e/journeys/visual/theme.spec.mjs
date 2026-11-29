// The System / Light / Dark switch in the rail (documents/design.md): pressing one marks it
// pressed and sets data-theme on <html> (System removes it and follows the device), the
// choice survives a reload and other pages (localStorage atlas.theme), and the page really
// changes colour: the ground is warm stone in light, graphite in dark.

import { test, expect, shot } from "../../lib/owner.mjs";
import { settle, screensSeed } from "../../lib/screens.mjs";

test.use({ worldOptions: { purpose: "visual", seedWith: screensSeed } });

const STONE = "rgb(246, 245, 240)"; // --ground light, #F6F5F0
const GRAPHITE = "rgb(19, 20, 22)"; // --ground dark, #131416

const pick = (page, mode) => page.locator(".rail").getByRole("button", { name: `${mode} theme` });
const ground = (page) => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
const ink = (page) => page.evaluate(() => getComputedStyle(document.body).color);
const pressed = async (page) => {
  const out = {};
  for (const mode of ["System", "Light", "Dark"]) out[mode] = await pick(page, mode).getAttribute("aria-pressed");
  return out;
};

for (const device of ["light", "dark"]) {
  test(`System, Light and Dark each apply and are remembered (device in ${device})`, async ({ owner }) => {
    await owner.emulateMedia({ colorScheme: device });
    await owner.goto("/skills");
    await settle(owner);
    // A fresh browser follows the device.
    await expect(owner.locator("html")).not.toHaveAttribute("data-theme", /./);
    expect(await pressed(owner)).toEqual({ System: "true", Light: "false", Dark: "false" });
    expect(await ground(owner)).toBe(device === "dark" ? GRAPHITE : STONE);
    await shot(owner, `system on a ${device} device`);

    const other = device === "dark" ? "Light" : "Dark";
    const inkBefore = await ink(owner);
    await pick(owner, other).click();
    await expect(owner.locator("html")).toHaveAttribute("data-theme", other.toLowerCase());
    expect(await pressed(owner)).toEqual({ System: "false", Light: String(other === "Light"), Dark: String(other === "Dark") });
    expect(await ground(owner)).toBe(other === "Dark" ? GRAPHITE : STONE);
    expect(await ink(owner), "the text colour flips too").not.toBe(inkBefore);
    await shot(owner, `${other.toLowerCase()} picked on a ${device} device`);

    // Survives a reload and another page, before any click.
    await owner.reload();
    await expect(owner.locator("html")).toHaveAttribute("data-theme", other.toLowerCase());
    expect(await ground(owner)).toBe(other === "Dark" ? GRAPHITE : STONE);
    await owner.goto("/memory");
    await expect(owner.locator("html")).toHaveAttribute("data-theme", other.toLowerCase());
    expect(await pressed(owner)).toEqual({ System: "false", Light: String(other === "Light"), Dark: String(other === "Dark") });
    expect(await owner.evaluate(() => localStorage.getItem("atlas.theme"))).toBe(other.toLowerCase());

    // Picking the device's own scheme explicitly sets it too.
    const same = device === "dark" ? "Dark" : "Light";
    await pick(owner, same).click();
    await expect(owner.locator("html")).toHaveAttribute("data-theme", same.toLowerCase());
    expect(await ground(owner)).toBe(device === "dark" ? GRAPHITE : STONE);

    // System hands it back to the device, also after a reload.
    await pick(owner, "System").click();
    await expect(owner.locator("html")).not.toHaveAttribute("data-theme", /./);
    expect(await pressed(owner)).toEqual({ System: "true", Light: "false", Dark: "false" });
    await owner.reload();
    await expect(owner.locator("html")).not.toHaveAttribute("data-theme", /./);
    expect(await ground(owner)).toBe(device === "dark" ? GRAPHITE : STONE);
    expect(await owner.evaluate(() => localStorage.getItem("atlas.theme"))).toBe("system");
    await shot(owner, `back to system on a ${device} device`);
  });
}

test("the theme switch is reachable and named on every width", async ({ owner }, info) => {
  const widths = info.project.name === "phone" ? [390, 320] : [1280];
  const full = info.project.use.viewport;
  try {
    for (const width of widths) {
      await owner.setViewportSize({ width, height: 800 });
      await owner.goto("/");
      const group = owner.getByRole("group", { name: "Appearance" });
      await expect(group).toBeVisible();
      for (const mode of ["System", "Light", "Dark"]) await expect(pick(owner, mode)).toBeVisible();
      await pick(owner, "Dark").click();
      expect(await ground(owner)).toBe(GRAPHITE);
      await shot(owner, `dark at ${width}px`);
      await pick(owner, "System").click();
    }
  } finally {
    await owner.setViewportSize(full);
  }
});
