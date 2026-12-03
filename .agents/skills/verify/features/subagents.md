# Slash commands and subagents

## Routes
None. No hub page shows slash commands or subagents yet.

## Sub-features
- Store: `<knowledge>/commands/<name>.md` and `<knowledge>/agents/<name>.md` in Claude
  Code's format (decision 0028 and "Slash commands and cross-agent subagents").
- Placement by mixtaped (`crates/mixtape-client/src/defs.rs`, `crates/mixtape-harness/src/commands.rs`):
  - Slash commands: Claude Code (`~/.claude/commands`, shared by Grok Build), Grok Build
    (`~/.grok/commands` when Claude Code is off/absent), Pi (`~/.pi/agent/prompts`), and
    OpenCode (`~/.config/opencode/commands`, rendered into
    `~/.local/share/mixtape/sources/rendered/opencode/commands/` read-only and linked).
  - Subagents: Claude Code (`~/.claude/agents`, shared by Grok Build), Grok Build
    (`~/.grok/agents` when Claude Code is off/absent), OpenCode
    (`~/.config/opencode/agents`, rendered), and Codex (`~/.codex/agents/<name>.toml`,
    rendered).
  - Per-agent `off` exceptions live in `[command.<name>]` and `[agent.<name>]` in
    `mixtape/placements.toml`. Definitions that set keys another agent cannot carry over
    (e.g. `tools`, `permissionMode`, `hooks`, `context: fork`) are skipped for that agent
    and reported.
  - Both commands and subagents must pass `installable_text` (<= 256 KiB, UTF-8, no
    external symlink), match the pinned bytes in the signed commit, and parse.
- Outside scan: `mixtape_fs::outside::scan` reports commands and subagents outside Mixtape
  (`Outside::defs`, `command:` and `agent:` keys in `[keep]`) with `to_store` conversion
  and clash detection.
- The hub shows subagents only as a count in a machine's report line on the Machines page
  ("2 subagents"), from what mixtaped reports.

## How to get to it (owner's view)
Not reachable in the hub UI yet: there is no Commands or Subagents section, list, page or
editor. Placed on machines by `mixtaped run`.

## Journeys
None yet (covered by Rust unit/integration/golden tests in `mixtape-core`,
`mixtape-harness`, `mixtape-fs` and `mixtape-client`).

## Evidence
None.

## Gaps
- No UI to list, read, edit, switch agents for, or bring in slash commands or subagents;
  `agents/reviewer.md` and `commands/*.md` appear nowhere in the catalog screens. The
  Machines page's report count belongs to the machines/client area.
- The check before sending does not yet list commands/subagents that can run something by
  itself (`Definition::runs_by_itself` is ready).
- End-to-end journeys for rendered Codex/OpenCode subagents and Pi/OpenCode commands are
  not yet in `e2e/journeys/harnesses/`.

## Gotchas
None.
