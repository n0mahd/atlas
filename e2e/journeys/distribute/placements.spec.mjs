// Where skills go (documents/skills.md, decision 0027): per-agent switches and
// "only these projects" in <knowledge>/mixtape/placements.toml, carried by Send and applied
// by mixtaped, and project checkouts on a machine getting their project skills linked.
// Here the owner edits the plain file (a supported way to change Mixtape) and commits it,
// so the journey is about what mixtaped does with it; the hub's switches and Use in… that
// write the same file are driven in catalog/switches.spec.mjs.

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { test, expect, shot } from "../../lib/owner.mjs";
import { machine, sandboxEnv } from "../../lib/world.mjs";
import { mixtaped, commitFiles, copy, installHarnesses, pairMachine, put, sendNow } from "../../lib/distribute.mjs";
import { agentsOnHub, flash, press } from "../../lib/library.mjs";

test.use({
  // Switches show on a skill's page only for agents set up on the hub's own machine.
  worldOptions: { tag: "placements", seedWith: (world) => agentsOnHub(world, ".claude", ".codex", ".pi/agent") },
});

// The folders each agent reads skills from in the home folder (mixtape_harness::layouts).
const READS = {
  "claude-code": [".claude/skills"],
  codex: [".agents/skills", ".codex/skills"],
  "open-code": [".config/opencode/skills", ".claude/skills", ".agents/skills"],
  pi: [".pi/agent/skills", ".agents/skills"],
};

const opencodeText = '// my OpenCode config\n{\n  "theme": "tokyonight", // keep this comment\n  "permission": {\n    "bash": "ask" // mine\n  }\n}\n';
const codexText = '# my Codex config\nmodel = "o4"  # keep me\n';
const piText = JSON.stringify({ defaultModel: "sonnet" }, null, 2) + "\n";

/** Whether `agent` has switched skill `name` off in its own settings on machine `m`. */
function switchedOff(m, agent, name) {
  const read = (rel) => (m.exists(rel) ? m.read(rel) : "");
  switch (agent) {
    case "claude-code":
      return JSON.parse(read(".claude/settings.json") || "{}").skillOverrides?.[name] === "off";
    case "codex":
      return new RegExp(`\\[\\[skills\\.config\\]\\][^\\[]*${name}/SKILL\\.md[^\\[]*enabled = false`).test(read(".codex/config.toml"));
    case "open-code":
      return new RegExp(`"${name}": "deny"`).test(read(".config/opencode/opencode.jsonc"));
    case "pi":
      return (JSON.parse(read(".pi/agent/settings.json") || "{}").skills ?? []).some((s) => s.startsWith("-") && s.includes(`${name}/SKILL.md`));
    default:
      return false;
  }
}

/** Whether `agent` would load skill `name` from its home folders on machine `m`. */
const sees = (m, agent, name) => READS[agent].some((d) => m.exists(`${d}/${name}/SKILL.md`)) && !switchedOff(m, agent, name);

test("switches in placements.toml reach each agent's own setting; the owner's entries stay", async ({ owner, world }) => {
  const m = machine(world, "laptop");
  installHarnesses(m, ["claude", "codex", "opencode", "pi"]);
  put(m, ".config/opencode/opencode.jsonc", opencodeText);
  put(m, ".codex/config.toml", codexText);
  put(m, ".pi/agent/settings.json", piText);

  const head = commitFiles(world, world.knowledge, {
    "mixtape/placements.toml": '[global.pdf-tools]\noff = ["open-code"]\n\n[global.deploy]\noff = ["claude-code", "pi"]\n',
  }, "Switch pdf-tools off for OpenCode and deploy off for Claude Code and Pi");
  await sendNow(owner);
  await pairMachine(owner, world, m);
  const run = await mixtaped(m, ["run"]);
  test.info().attach("mixtaped run", { body: run.out });
  expect(run.code, run.out).toBe(0);
  expect(fs.readFileSync(copy(m, "knowledge/mixtape/placements.toml"), "utf8"), "the update carried the file").toContain("open-code");
  expect(head).toBeTruthy();

  // Every format keeps what the owner wrote. A new key after the owner's last one needs a
  // comma after it (before its comment), which is the only change allowed to their lines.
  const opencodeNow = m.read(".config/opencode/opencode.jsonc").split("\n");
  for (const line of opencodeText.split("\n").filter(Boolean).filter((l) => !/^\s*}\s*$/.test(l))) {
    const [, code, comment] = line.match(/^(.*?)(\s*\/\/.*)?$/);
    const kept = opencodeNow.some((l) => l === line || (comment !== undefined && code.trim() !== "" && l === `${code},${comment}`));
    expect(kept, `OpenCode keeps the owner's line ${JSON.stringify(line)}`).toBe(true);
  }
  expect(m.read(".codex/config.toml").startsWith(codexText)).toBe(true);
  expect(JSON.parse(m.read(".pi/agent/settings.json")).defaultModel).toBe("sonnet");

  for (const agent of ["claude-code", "codex", "pi"]) expect(sees(m, agent, "pdf-tools"), `${agent} keeps pdf-tools`).toBe(true);
  expect(sees(m, "open-code", "pdf-tools"), "OpenCode doesn't load pdf-tools").toBe(false);
  for (const agent of ["codex", "open-code"]) expect(sees(m, agent, "deploy"), `${agent} keeps deploy`).toBe(true);
  for (const agent of ["claude-code", "pi"]) expect(sees(m, agent, "deploy"), `${agent} doesn't load deploy`).toBe(false);
});

test("a switch flipped on the skill page reaches the machine's agent settings, and back", async ({ owner, world }) => {
  const m = machine(world, "desk");
  installHarnesses(m, ["claude", "codex", "pi"]);
  put(m, ".codex/config.toml", codexText);
  await pairMachine(owner, world, m);

  // Only Codex's switches: the other journeys here change Claude's, Pi's and OpenCode's.
  const sw = (agent, skill) => owner.getByRole("switch", { name: `${agent} uses ${skill}` });
  await owner.goto("/skills/private/pdf-tools");
  await expect(sw("Codex", "pdf-tools")).toHaveAttribute("aria-checked", "true");
  await press(owner, sw("Codex", "pdf-tools"), /turned=off.*agent=codex/);
  await expect(flash(owner)).toContainText("Turned off for Codex");
  await owner.goto("/skills/private/deploy");
  await expect(sw("Codex", "deploy")).toHaveAttribute("aria-checked", "true");
  await press(owner, sw("Codex", "deploy"), /turned=off.*agent=codex/);
  await expect(flash(owner)).toContainText("Turned off for Codex");
  await shot(owner, "deploy switched off for Codex");
  // The switches commit and send; Send now finds nothing left, or sends what is.
  await sendNow(owner);

  let run = await mixtaped(m, ["run"]);
  test.info().attach("mixtaped run after switching off", { body: run.out });
  expect(run.code, run.out).toBe(0);
  expect(sees(m, "codex", "pdf-tools"), "Codex doesn't load pdf-tools").toBe(false);
  expect(sees(m, "codex", "deploy"), "Codex doesn't load deploy").toBe(false);
  expect(sees(m, "claude-code", "pdf-tools"), "Claude keeps pdf-tools").toBe(true);
  expect(sees(m, "pi", "pdf-tools"), "Pi keeps pdf-tools").toBe(true);
  expect(m.read(".codex/config.toml").startsWith(codexText), "Codex keeps the owner's lines").toBe(true);

  await owner.goto("/skills/private/pdf-tools");
  await press(owner, sw("Codex", "pdf-tools"), /turned=on.*agent=codex/);
  await expect(flash(owner)).toContainText("Turned on for Codex");
  await sendNow(owner);
  run = await mixtaped(m, ["run"]);
  expect(run.code, run.out).toBe(0);
  expect(sees(m, "codex", "pdf-tools"), "Codex loads pdf-tools again").toBe(true);
  expect(m.read(".codex/config.toml"), "pdf-tools's switch entry is gone").not.toMatch(/pdf-tools\/SKILL\.md/);
  expect(sees(m, "codex", "deploy"), "the other switch stays").toBe(false);
});

test("a checkout of shop gets its project skill linked, kept out of git", async ({ owner, world }) => {
  const m = machine(world, "box");
  installHarnesses(m, ["claude", "codex"]);
  const checkout = path.join(m.home, "Projects/shop");
  execFileSync("git", ["clone", "-q", path.join(world.remotes, "shop.git"), checkout], { env: sandboxEnv(m.home) });

  commitFiles(world, world.knowledge, { "mixtape/placements.toml": '[global.review]\nonly-projects = ["shop"]\n' }, "review only in shop");
  await sendNow(owner);
  await pairMachine(owner, world, m);
  const run = await mixtaped(m, ["run"]);
  test.info().attach("mixtaped run", { body: run.out });
  expect(run.code, run.out).toBe(0);

  // Claude Code doesn't read .agents/skills, so the project skill is linked for it.
  expect(fs.readlinkSync(path.join(checkout, ".claude/skills/stock"))).toBe("../../.agents/skills/stock");
  expect(fs.existsSync(path.join(checkout, ".claude/skills/stock/SKILL.md"))).toBe(true);
  const exclude = fs.readFileSync(path.join(checkout, ".git/info/exclude"), "utf8");
  expect(exclude).toContain(".claude/skills/stock");
  expect(execFileSync("git", ["status", "--porcelain"], { cwd: checkout, env: sandboxEnv(m.home), encoding: "utf8" }), "the checkout stays clean").toBe("");

  // review is used in shop only: linked into the checkout, not the home folders.
  expect(m.exists(".claude/skills/review")).toBe(false);
  expect(m.exists(".agents/skills/review")).toBe(false);
  expect(fs.existsSync(path.join(checkout, ".claude/skills/review/SKILL.md"))).toBe(true);
});
