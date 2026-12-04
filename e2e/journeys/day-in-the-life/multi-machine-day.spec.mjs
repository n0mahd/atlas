// A day with two machines, as the owner lives it. `workstation` (Claude Code, Codex, Pi,
// OpenCode) and `laptop` (Claude Code, Gemini CLI, Cursor) pair and take update 1. One tap
// on Home unlocks background sync; the day's routine work (a skill, the global
// instructions, a memory note brought in, a skill turned off for one agent) then reaches
// workstation with no further tap while laptop stays off. A new hook still asks for the
// passkey and shows on Check before sending. Lock now makes the next routine save ask
// again, and that owner-signed update carries the revocation cutoff. Last, laptop comes
// back with a hand edit in one of Mixtape's copies: it catches up to the newest update in
// one run, keeps the edit in ~/.local/state/mixtape-client/replaced, and Machines says so.
// Then a fringe case: with background sync unlocked again, an owner-signed hook change
// followed by a delegated routine update while both machines are off. The machines refuse
// the delegated update (it can't vouch for the hook change they never saw); Machines says
// they need the passkey, and Send now signs the same content again so they catch up.
//
// Everything runs for real: the hub and mixtaped binaries, the passkey ceremonies (a
// virtual authenticator, whose signature counter is the tap count), git pushes to the
// world's bare remotes and the files mixtaped writes in each machine's home.

import fs from "node:fs";
import path from "node:path";
import { test, expect, shot, manualReview } from "../../lib/owner.mjs";
import { git, machine } from "../../lib/world.mjs";
import { atHead, lastCommit, openEditor, saveText } from "../../lib/catalog.mjs";
import { copy, installHarnesses, mixtaped, pairMachine, sendNow, updateCount } from "../../lib/distribute.mjs";
import { agentsOnHub, press, remoteHead, skillMd, write } from "../../lib/library.mjs";
import { clientRow, filesUnder, ledgerOf, makeWritable, noSideScroll, served, taps } from "../../lib/day.mjs";

/** Claude Code's folder name for a repo's memory: every non-alphanumeric becomes '-'. */
const memoryKey = (dir) => dir.replace(/[^A-Za-z0-9]/g, "-");
const STANDUP =
  "---\nname: standup-time\ndescription: Stand-up is at 09:30 UTC\nmetadata:\n  type: project\n---\nStand-up is at 09:30 UTC, every weekday.\n";
const HOOK = "no-force-push";
const LAPTOP_EDIT = "Laptop-only note: run the deploy from the VPN.";

test.use({
  worldOptions: {
    tag: "day",
    seedWith: (world) => {
      // The hub's own machine has Claude Code (switches show for agents set up there) and
      // a memory note Claude Code wrote for the shop repo, not yet in Mixtape.
      agentsOnHub(world, ".claude", ".codex", ".pi/agent");
      const mem = path.join(world.home, `.claude/projects/${memoryKey(path.join(world.projectsDir, "shop"))}/memory`);
      write(path.join(mem, "standup-time.md"), STANDUP);
      write(path.join(mem, "MEMORY.md"), "- [standup-time.md](standup-time.md)\n");
    },
  },
});
test.describe.configure({ mode: "serial" });
// Each step drives several real mixtaped runs and passkey ceremonies.
test.setTimeout(120000);

let workstation;
let laptop;
const applied = {}; // the update each machine last applied, by machine name

/** Runs mixtaped on `m` and checks it applied update `n`. */
async function runOn(m, n) {
  const r = await mixtaped(m, ["run"]);
  test.info().attach(`mixtaped run on ${m.name} (update ${n})`, { body: r.out });
  expect(r.code, r.out).toBe(0);
  expect(r.out).toContain(`Update ${n} is applied.`);
  applied[m.name] = n;
  return r;
}

/** A routine save: it reaches the hub's remote with no tap and becomes the next update. */
async function expectAutoSent(owner, world, auth, before) {
  expect(await taps(auth), "no passkey tap").toBe(before.taps);
  expect(remoteHead(world, "Knowledge"), "the save was pushed").toBe(git(world, world.knowledge, "rev-parse", "HEAD"));
  expect(await updateCount(owner), "the save became the next update").toBe(before.updates + 1);
  return before.updates + 1;
}

test("two machines pair, take update 1 with one tap, and both show up to date", async ({ owner, world, auth }) => {
  workstation = machine(world, "workstation");
  installHarnesses(workstation, ["claude", "codex", "pi", "opencode"]);
  laptop = machine(world, "laptop");
  installHarnesses(laptop, ["claude", "gemini", "cursor"]);
  await pairMachine(owner, world, workstation);
  await pairMachine(owner, world, laptop);

  const before = await taps(auth);
  await sendNow(owner);
  expect(await taps(auth), "update 1 takes one tap").toBe(before + 1);
  expect(await updateCount(owner)).toBe(1);
  await runOn(workstation, 1);
  await runOn(laptop, 1);

  // What each machine got, for its own agents only.
  expect(workstation.link(".claude/skills/pdf-tools")).toBe(copy(workstation, "knowledge/skills/pdf-tools"));
  expect(workstation.link(".codex/AGENTS.md")).toBe(copy(workstation, "knowledge/AGENTS.md"));
  expect(workstation.read(".claude/settings.json")).toContain("mixtape:no-rm");
  expect(laptop.link(".claude/skills/pdf-tools")).toBe(copy(laptop, "knowledge/skills/pdf-tools"));
  expect(laptop.exists(".codex"), "laptop has no Codex, so gets none").toBe(false);

  await owner.goto("/machines");
  for (const name of ["workstation", "laptop"]) {
    await expect(clientRow(owner, name).locator(".row-desc.ok")).toHaveText(/^Update 1, up to date · seen just now$/);
  }
  await expect(ledgerOf(owner, "workstation").locator(".agent-name")).toHaveText(["Claude", "Codex", "OpenCode", "Pi"]);
  await expect(ledgerOf(owner, "laptop").locator(".agent-name")).toHaveText(["Claude", "Cursor", "Gemini"]);
  await noSideScroll(owner);
  await shot(owner, "machines: both up to date on update 1");
});

test("one tap on Home unlocks background sync for 24 hours", async ({ owner, auth }) => {
  await owner.goto("/");
  const band = owner.locator("section[data-sync]");
  await expect(band).toHaveAttribute("data-sync", "locked");
  const before = await taps(auth);
  await band.getByRole("button", { name: "Unlock for 24 hours" }).click();
  await expect(band).toHaveAttribute("data-sync", "unlocked");
  await expect(band).toContainText(/Background sync unlocked · (23h 59m|24h 0m) left/);
  expect(await taps(auth), "unlocking takes one tap").toBe(before + 1);
  await noSideScroll(owner);
  await shot(owner, "home: background sync unlocked");
});

test("the day's routine work reaches workstation with no tap while laptop is off", async ({ owner, world, auth }) => {
  const start = await taps(auth);
  const state = async () => ({ taps: start, updates: await updateCount(owner) });

  // 1. A skill, edited in the hub.
  let before = await state();
  await owner.goto("/skills/private/pdf-tools");
  await openEditor(owner, "pdf-tools");
  await saveText(owner, skillMd("pdf-tools", "Read and merge PDF files", "Use qpdf. Never upload a PDF anywhere."));
  await expect(owner).toHaveURL(/\/skills\/private\/pdf-tools\?.*sent=1/);
  await expect(owner.locator(".flash")).toHaveText("Saved");
  await shot(owner, "skill saved and synced with no tap");
  let n = await expectAutoSent(owner, world, auth, before);
  expect((await served(world, workstation)).by, `update ${n} is signed by the delegation`).toBe("delegation");
  await runOn(workstation, n);
  expect(fs.readFileSync(copy(workstation, "knowledge/skills/pdf-tools/SKILL.md"), "utf8")).toContain("Never upload a PDF anywhere.");

  // 2. The global instructions.
  before = await state();
  await owner.goto("/instructions/global/AGENTS.md");
  await openEditor(owner, "Global AGENTS.md");
  await saveText(owner, "# Global agent instructions\n\nAlways use the simplest solution that works.\n\nWrite the test first.\n");
  await expect(owner).toHaveURL(/\/instructions\/global\/AGENTS\.md\?.*sent=1/);
  await shot(owner, "global instructions saved and synced with no tap");
  n = await expectAutoSent(owner, world, auth, before);
  await runOn(workstation, n);
  expect(workstation.read(".codex/AGENTS.md")).toContain("Write the test first.");
  expect(workstation.read(".pi/agent/AGENTS.md")).toContain("Write the test first.");

  // 3. A memory note Claude Code wrote on the hub's machine, brought in.
  before = await state();
  await owner.goto("/memory");
  const outside = owner.locator("section#outside");
  await expect(outside).toContainText("standup-time.md");
  await press(owner, outside.getByRole("button", { name: "Bring standup-time.md into Mixtape" }), /\/memory.*sent=1/);
  await shot(owner, "memory note brought in and synced with no tap");
  n = await expectAutoSent(owner, world, auth, before);
  expect(lastCommit(world, world.knowledge).files).toContain("memory/projects/shop/standup-time.md");
  await runOn(workstation, n);
  expect(fs.readFileSync(copy(workstation, "knowledge/memory/projects/shop/standup-time.md"), "utf8")).toBe(STANDUP);

  // 4. A skill turned off for one agent (a restrictive placements change).
  before = await state();
  await owner.goto("/skills/private/pdf-tools");
  await press(owner, owner.getByRole("switch", { name: "Claude uses pdf-tools" }), /turned=off.*sent=1|sent=1.*turned=off/);
  await expect(owner.getByRole("switch", { name: "Claude uses pdf-tools" })).toHaveAttribute("aria-checked", "false");
  await shot(owner, "pdf-tools off for Claude, synced with no tap");
  n = await expectAutoSent(owner, world, auth, before);
  expect(lastCommit(world, world.knowledge).files).toEqual(["mixtape/placements.toml"]);
  await runOn(workstation, n);
  expect(workstation.link(".claude/skills/pdf-tools"), "Claude Code no longer gets pdf-tools").toBeNull();
  expect(workstation.link(".claude/skills/deploy"), "its other skills stay").toBe(copy(workstation, "knowledge/skills/deploy"));
  expect(workstation.link(".agents/skills/pdf-tools"), "Codex still gets it").toBe(copy(workstation, "knowledge/skills/pdf-tools"));

  expect(await taps(auth), "four routine changes, no passkey tap").toBe(start);

  // Machines: workstation up to date, laptop four updates behind.
  await owner.goto("/machines");
  await expect(clientRow(owner, "workstation").locator(".row-desc.ok")).toHaveText(new RegExp(`^Update ${n}, up to date`));
  await expect(clientRow(owner, "laptop").locator(".row-desc.warn").first()).toHaveText(/^Update 1, 4 behind · seen/);
  await expect(clientRow(owner, "laptop")).toContainText("Applies at the next check, within a minute");
  await noSideScroll(owner);
  await shot(owner, "machines: workstation current, laptop 4 behind");
});

test("a new hook doesn't sync on its own: Check before sending, then one tap", async ({ owner, world, auth }) => {
  const before = await taps(auth);
  const updates = await updateCount(owner);
  await owner.goto("/hooks/new");
  await owner.getByLabel("Name", { exact: true }).fill(HOOK);
  await owner.getByLabel("Description").fill("Stop git push --force");
  await owner.getByText("Before a tool", { exact: true }).click();
  await owner.getByLabel("Tools").fill("Bash");
  await owner.getByLabel("Text").fill('#!/bin/sh\ncase "$*" in *"push --force"*) exit 2 ;; esac\nexit 0\n');
  manualReview(owner);
  try {
    await press(owner, owner.getByRole("button", { name: "Create" }), /\/send\/review\//);
    expect(await taps(auth), "nothing signed yet").toBe(before);
    expect(remoteHead(world, "Knowledge"), "nothing leaves the hub before the tap").not.toBe(git(world, world.knowledge, "rev-parse", "HEAD"));
    const check = owner.locator("li.hook-check");
    await expect(check).toHaveCount(1);
    await expect(check.locator(".row-name")).toHaveText(HOOK);
    await expect(check.getByRole("img", { name: "New hook" })).toBeVisible();
    await expect(check).toContainText('push --force"*) exit 2');
    await noSideScroll(owner);
    await shot(owner, "check before sending: the new hook");
    await press(owner, owner.locator("section[data-pending] [data-action='send']"), /sent=1/);
  } finally {
    manualReview(owner, false);
  }
  expect(await taps(auth), "the hook took one tap").toBe(before + 1);
  const n = updates + 1;
  expect(await updateCount(owner), "one update: nothing went out on its own").toBe(n);
  expect(remoteHead(world, "Knowledge")).toBe(git(world, world.knowledge, "rev-parse", "HEAD"));
  expect(lastCommit(world, world.knowledge).subject).toBe(`Create hook ${HOOK} in Mixtape`);
  expect((await served(world, workstation)).by, "the owner's passkey signed it").toBe("passkey");
  await runOn(workstation, n);
  const settings = JSON.parse(workstation.read(".claude/settings.json"));
  expect(JSON.stringify(settings.hooks.PreToolUse)).toContain(`# mixtape:${HOOK}`);
  expect(workstation.read(".codex/hooks.json")).toContain(`mixtape:${HOOK}`);
});

test("Lock now: the next routine save asks for the passkey and carries the cutoff", async ({ owner, world, auth }) => {
  await owner.goto("/");
  const band = owner.locator("section[data-sync]");
  await expect(band).toHaveAttribute("data-sync", "unlocked");
  await band.getByRole("button", { name: "Lock now" }).click();
  await owner.waitForURL((u) => u.pathname === "/");
  await expect(band).toHaveAttribute("data-sync", "locked");
  await shot(owner, "home: locked again");
  const locked = Math.floor(Date.now() / 1000);

  const before = await taps(auth);
  const updates = await updateCount(owner);
  await owner.goto("/memory/user-tz");
  await openEditor(owner, "user-tz");
  await saveText(
    owner,
    "---\nname: user-tz\ndescription: The owner's time zone\nmetadata:\n  type: user\n  host: all\n---\nEastern, and stand-up is in UTC. See [[verify-outcomes]].\n",
  );
  await expect(owner).toHaveURL(/sent=1/);
  expect(await taps(auth), "a routine save asks for the passkey again").toBe(before + 1);
  const n = updates + 1;
  expect(await updateCount(owner)).toBe(n);
  const update = await served(world, workstation);
  expect(update.number).toBe(n);
  expect(update.by).toBe("passkey");
  expect(update.manifest.delegations_not_before, "the owner's update revokes earlier delegations").toBeGreaterThanOrEqual(locked - 5);
  expect(update.manifest.delegations_not_before).toBeLessThanOrEqual(locked + 5);
  await runOn(workstation, n);
  const state = JSON.parse(workstation.read(".local/state/mixtape-client/state.json"));
  expect(state.delegations_not_before, "workstation keeps the cutoff").toBe(update.manifest.delegations_not_before);
});

test("laptop comes back, catches up in one run and keeps its own edit", async ({ owner, world }) => {
  const latest = await updateCount(owner);
  expect(applied.laptop).toBe(1);
  expect(latest - applied.laptop, "laptop missed delegated and owner-signed updates").toBeGreaterThanOrEqual(6);

  // The owner edits Mixtape's copy of deploy on laptop by hand (it is read-only).
  const file = copy(laptop, "knowledge/skills/deploy/SKILL.md");
  const original = fs.readFileSync(file, "utf8");
  makeWritable(file);
  fs.writeFileSync(file, `${original}\n${LAPTOP_EDIT}\n`);

  await runOn(laptop, latest);
  // Every update it missed is in: the skill edit, instructions, the note, the switch, the hook.
  expect(fs.readFileSync(copy(laptop, "knowledge/skills/pdf-tools/SKILL.md"), "utf8")).toContain("Never upload a PDF anywhere.");
  expect(laptop.read(".claude/CLAUDE.md")).toContain(copy(laptop, "knowledge/AGENTS.md"));
  expect(fs.readFileSync(copy(laptop, "knowledge/AGENTS.md"), "utf8")).toContain("Write the test first.");
  expect(fs.existsSync(copy(laptop, "knowledge/memory/projects/shop/standup-time.md"))).toBe(true);
  expect(laptop.link(".claude/skills/pdf-tools"), "pdf-tools is off for Claude Code here too").toBeNull();
  expect(laptop.read(".claude/settings.json")).toContain(`mixtape:${HOOK}`);
  const state = JSON.parse(laptop.read(".local/state/mixtape-client/state.json"));
  expect(state.last_applied).toBe(latest);
  expect(state.delegations_not_before, "laptop learned the cutoff too").toBeGreaterThan(0);

  // The copy is the hub's again; the hand edit is kept, byte for byte.
  expect(fs.readFileSync(file, "utf8")).toBe(original);
  const replaced = path.join(laptop.home, ".local/state/mixtape-client/replaced");
  const kept = filesUnder(replaced).filter((rel) => rel.endsWith("skills/deploy/SKILL.md"));
  expect(kept, filesUnder(replaced).join("\n")).toHaveLength(1);
  expect(fs.readFileSync(path.join(replaced, kept[0]), "utf8")).toContain(LAPTOP_EDIT);

  await owner.goto("/machines");
  const row = clientRow(owner, "laptop");
  await expect(row.locator(".row-desc.ok")).toHaveText(new RegExp(`^Update ${latest}, up to date`));
  await expect(row).toContainText("Kept 1 local edit");
  await expect(row.getByText("Kept 1 local edit")).toHaveAttribute("title", /~\/\.local\/state\/mixtape-client\/replaced/);
  await expect(row).not.toContainText("Applies at the next check");
  await expect(clientRow(owner, "workstation").locator(".row-desc.ok")).toHaveText(new RegExp(`^Update ${latest}, up to date`));
  await noSideScroll(owner);
  await shot(owner, "machines: laptop caught up, one local edit kept");

  // A second run on either machine changes nothing.
  for (const m of [laptop, workstation]) {
    const again = await mixtaped(m, ["run"]);
    expect(again.code, again.out).toBe(0);
    expect(again.out).not.toContain("is applied.");
  }
  expect(atHead(world, world.knowledge, "skills/deploy/SKILL.md"), "the hand edit never reached the hub").not.toContain(LAPTOP_EDIT);
});

test("a machine that missed an owner-signed hook change refuses the delegated update after it; Send now catches it up", async ({ owner, world, auth }) => {
  await owner.goto("/");
  const band = owner.locator("section[data-sync]");
  await band.getByRole("button", { name: "Unlock for 24 hours" }).click();
  await expect(band).toHaveAttribute("data-sync", "unlocked");

  // While both machines are off: an owner-signed hook change...
  let before = await taps(auth);
  await owner.goto("/hooks/global/no-rm/edit");
  await owner.getByLabel("Script text").fill("#!/bin/sh\n# Tightened today.\nexit 0\n");
  await press(owner, owner.getByRole("button", { name: "Save" }), /\/hooks\?.*sent=1/);
  expect(await taps(auth), "a hook change takes a tap even while unlocked").toBe(before + 1);
  // ...then a routine save, which the delegation signs.
  before = await taps(auth);
  await owner.goto("/memory/user-tz");
  await openEditor(owner, "user-tz");
  await saveText(owner, "---\nname: user-tz\ndescription: The owner's time zone\nmetadata:\n  type: user\n  host: all\n---\nEastern. See [[verify-outcomes]].\n");
  await expect(owner).toHaveURL(/sent=1/);
  expect(await taps(auth)).toBe(before);
  const delegated = await served(world, workstation);
  expect(delegated.by).toBe("delegation");

  // workstation would take the hook change on the delegation's word alone: it refuses.
  const r = await mixtaped(workstation, ["run"]);
  test.info().attach("mixtaped on workstation", { body: r.out });
  expect(r.code, r.out).not.toBe(0);
  expect(r.out).toContain(`refused update ${delegated.number}: this delegated update goes outside routine sync scope`);
  expect(r.out).toContain("hooks/no-rm/check.sh changes hooks");
  expect(fs.readFileSync(copy(workstation, "knowledge/hooks/no-rm/check.sh"), "utf8"), "nothing applied").not.toContain("Tightened today.");

  await owner.goto("/machines");
  const row = clientRow(owner, "workstation");
  await expect(row.locator(".row-desc.warn").first()).toHaveText(new RegExp(`^Update ${applied.workstation}, 2 behind`));
  await expect(row).toContainText("Needs an update signed with your passkey: Send now in Settings");
  await expect(row).not.toContainText("Applies at the next check");
  await expect(row).toContainText(`refused update ${delegated.number}`);
  await noSideScroll(owner);
  await shot(owner, "machines: workstation waits for the passkey");

  // Send now signs the same content with the passkey (it used to say there was nothing new).
  before = await taps(auth);
  await sendNow(owner);
  await expect(owner).toHaveURL(/flash=sent/);
  expect(await taps(auth), "one tap").toBe(before + 1);
  const resigned = await served(world, workstation);
  expect(resigned.number).toBe(delegated.number + 1);
  expect(resigned.by).toBe("passkey");
  expect(resigned.manifest.sources).toEqual(delegated.manifest.sources);
  for (const m of [workstation, laptop]) {
    await runOn(m, resigned.number);
    expect(fs.readFileSync(copy(m, "knowledge/hooks/no-rm/check.sh"), "utf8")).toContain("Tightened today.");
  }
  await owner.goto("/machines");
  for (const name of ["workstation", "laptop"])
    await expect(clientRow(owner, name).locator(".row-desc.ok")).toHaveText(new RegExp(`^Update ${resigned.number}, up to date`));
  await shot(owner, "machines: both caught up after Send now");

  // And background sync carries on for both: the next routine save applies everywhere.
  await owner.goto("/memory/verify-outcomes");
  await openEditor(owner, "verify-outcomes");
  await saveText(owner, "---\nname: verify-outcomes\ndescription: Verify outcomes, not status\nmetadata:\n  type: feedback\n  host: all\n---\nLook at the screen.\n");
  await expect(owner).toHaveURL(/sent=1/);
  const next = await served(world, workstation);
  expect(next.by).toBe("delegation");
  for (const m of [workstation, laptop]) await runOn(m, next.number);
});
