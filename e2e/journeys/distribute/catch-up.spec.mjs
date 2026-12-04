// A machine paired while background sync signs the newest update (decision "Bootstrap from
// the newest owner-signed update"). A delegated update can't be a machine's first, so the
// hub hands a new machine the newest update the owner's passkey signed, and mixtaped takes
// the delegated one on top in the same run: one `mixtaped run`, no passkey tap, and the
// machine is on the newest. Pairing it again keeps what it applied.

import fs from "node:fs";
import { test, expect, shot } from "../../lib/owner.mjs";
import { machine } from "../../lib/world.mjs";
import { openEditor, saveText } from "../../lib/catalog.mjs";
import { copy, mixtaped, pairMachine, sendNow, updateCount } from "../../lib/distribute.mjs";
import { clientRow, noSideScroll, served, taps } from "../../lib/day.mjs";

test.use({ worldOptions: { tag: "catch-up" } });
test.describe.configure({ mode: "serial" });
test.beforeEach(({}, info) => test.skip(info.project.name !== "desktop", "nothing here depends on the width"));
test.setTimeout(120000);

const NOTE =
  "---\nname: user-tz\ndescription: The owner's time zone\nmetadata:\n  type: user\n  host: all\n---\nEastern. Caught up in one run.\n";
const appliedOn = (m) => JSON.parse(m.read(".local/state/mixtape-client/state.json")).last_applied;

test("a machine paired during background sync takes the owner's update, then the newest, in one run with no tap", async ({ owner, world, auth }) => {
  const first = machine(world, "first");
  await pairMachine(owner, world, first);
  let before = await taps(auth);
  await sendNow(owner);
  expect(await taps(auth), "update 1 takes one tap").toBe(before + 1);
  expect((await mixtaped(first, ["run"])).out).toContain("Update 1 is applied.");

  // One tap unlocks background sync; a routine save then becomes update 2, which only the
  // delegation signs.
  await owner.goto("/");
  const band = owner.locator("section[data-sync]");
  await band.getByRole("button", { name: "Unlock for 24 hours" }).click();
  await expect(band).toHaveAttribute("data-sync", "unlocked");
  before = await taps(auth);
  await owner.goto("/memory/user-tz");
  await openEditor(owner, "user-tz");
  await saveText(owner, NOTE);
  await expect(owner).toHaveURL(/sent=1/);
  expect(await updateCount(owner)).toBe(2);
  expect((await served(world, first)).by, "update 2 is the delegation's").toBe("delegation");

  // A brand-new machine: the hub hands it update 1 first, and one run ends on update 2.
  const fresh = machine(world, "fresh");
  await pairMachine(owner, world, fresh);
  const start = await served(world, fresh);
  expect([start.number, start.by], "a new machine starts from the owner's update").toEqual([1, "passkey"]);
  const r = await mixtaped(fresh, ["run"]);
  test.info().attach("mixtaped run on fresh", { body: r.out });
  expect(r.code, r.out).toBe(0);
  expect(r.out).toContain("Update 1 is applied.");
  expect(r.out).toContain("Update 2 is applied.");
  expect(r.out).not.toContain("refused");
  expect(appliedOn(fresh)).toBe(2);
  expect(fs.readFileSync(copy(fresh, "knowledge/memory/user-tz.md"), "utf8")).toBe(NOTE);
  expect(await taps(auth), "no passkey tap for any of it").toBe(before);

  // The machine already on update 1 takes update 2 straight away.
  const r1 = await mixtaped(first, ["run"]);
  expect(r1.code, r1.out).toBe(0);
  expect(r1.out).toContain("Update 2 is applied.");
  expect(r1.out).not.toContain("Update 1 is applied.");

  await owner.goto("/machines");
  for (const name of ["first", "fresh"])
    await expect(clientRow(owner, name).locator(".row-desc.ok")).toHaveText(/^Update 2, up to date · seen just now$/);
  await noSideScroll(owner);
  await shot(owner, "machines: a machine paired during background sync is up to date");

  // Paired again with the same hub, it keeps what it applied and has nothing to do.
  await pairMachine(owner, world, fresh);
  expect(appliedOn(fresh)).toBe(2);
  const again = await mixtaped(fresh, ["run"]);
  expect(again.code, again.out).toBe(0);
  expect(again.out).not.toContain("is applied.");
  await owner.goto("/machines");
  await expect(clientRow(owner, "fresh")).toHaveCount(1);
  await expect(clientRow(owner, "fresh").locator(".row-desc.ok")).toHaveText(/^Update 2, up to date/);
  expect(await taps(auth)).toBe(before);
});
