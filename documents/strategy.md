# Strategy

## Purpose
One place for your complete agent setup: skills, instruction files, memory, hooks and MCP
servers, kept once in your own hub and carried to every machine, harness and login.
Subagent definitions are in scope for Claude Code (decision 0028); other harnesses'
subagents and slash commands are planned next.
Permissions and harness defaults (allowed tools, model, sandbox) need their own decision
first, because they are security-sensitive.

## Position
Tools like Toolport cover MCP servers, skills and rules for many harnesses through a local
gateway and a paid sync service. Atlas covers fewer harnesses but the whole setup, memory and
hooks included, with a self-hosted hub as the source of truth instead of a hosted service.

## Priorities (in order)
1. Nothing is lost: every change is a git commit and can be undone.
2. Harnesses keep working when the hub is down (local copies, not live reads).
3. Easy to review and edit: one UI for skills, instructions, memory, hooks
   and MCPs.
4. One project owns everything. No second tool alongside it (no Toolport).

## Invariants
- Git is the store and the history. Files stay plain markdown/TOML so agents and editors
  can still edit them directly.
- The client writes only entries it manages in a harness's config and leaves hand edits.
- Secrets never enter git or the client's rendered files except where a harness needs a
  token to reach the hub's MCP gateway.
- Project skills belong to their project repo; Atlas commits edits there (to `main`).

## Direction
Build order: (1) read-only hub, (2) editing, (3) client service and local
app, replacing `~/Knowledge/bin/sync` and `link-agents`, (4) MCP list, gateway and
keystore. Each phase must work on its own. The hub is not tied to one machine.

## Debt register
- Reading trusts the `Tailscale-User-Login` header from `tailscale serve` (decision 0012);
  writes need a passkey (0016). Any process running as the hub's user can reach the socket.
- Sessions and passkey ceremonies live in memory, so a hub restart signs the owner out.
- Pages share one read of the store for 3 seconds (saves through Atlas clear it), so a
  change made outside Atlas can take that long to show. A file watcher would remove the
  delay if it ever matters.
- The first-run window trusts any allowed Tailscale login while no passkey exists
  (decision 0018); the local app's first-run wizard takes onboarding over in phase 3.
- Saving runs `git` in project repos the owner also works in by hand; a save refuses when
  the file has other uncommitted changes, but can't stop the owner committing meanwhile.
- Links inside a repo are followed unless they point at a hidden file (`.env`, `.git`).
  Stricter would be "only files git tracks"; revisit when edits commit through Atlas.
- One hook script and matcher can't serve every harness: Antigravity names tools
  differently (`run_command`, not `Bash`) and sends different JSON. For now `harnesses` in
  `hook.toml` limits a hook; per-harness matchers would fix it properly.
- Atlas adds an `@` import to Claude's `CLAUDE.md` but has no way yet to remove it when a
  machine stops being managed.
- Machines install atlasd with `curl <hub>/install | sh -s -- <code>`; the hub serves
  builds it was given in `<state>/dist/` (static musl builds via `cargo zigbuild`), checked
  by SHA-256 in the script. They aren't signed yet: signed release builds from CI are the
  fix. Linux only for now; macOS needs a build and a launchd job instead of systemd.
- Installing over SSH from the Machines page (decision 0025) runs inside the request, up to
  3 minutes, with no progress until it ends. A Tailscale SSH policy in `check` mode wants
  a browser sign-in that BatchMode can't give, so it only times out. A background job with
  streamed output would fix both if it matters.
- Harness folder paths in `atlas-harness` for Claude Code, Codex, OpenCode and Pi come from
  the existing `link-agents` script, not from each harness's docs (Amp, Muse and Herdr were
  checked, decision 0021; Grok Build, 0022). Check them when phase 3 writes to them.
- Skill placements (decision 0027): bringing in items seen only on other machines needs
  Local Atlas or a reviewed upload, since the hub reads only its own machine. A wanted
  agent can still get a skill from two folders it reads when the cheapest set of folders
  overlaps (OpenCode reads both `~/.claude/skills` and `~/.agents/skills`, as before
  0027); harnesses show the copy once by name, but it is untidy. `atlas/placements.toml`
  is rewritten by Atlas, so comments in it are lost.
- `atlas-web::change` checks each touched path with its own `git status`; a bulk change of
  hundreds of skills would want one batched status call. Fine for tens.
- MCP slice 1 (decision 0032) writes local servers for Claude Code, Codex, OpenCode, Pi and
  Antigravity only; Amp (`amp.mcpServers`), Muse (`mcpServers` in its `settings.json`) and
  Grok Build (`[mcp_servers]` in `.grok/config.toml`) come later. The formats for OpenCode
  and Pi weren't run against the harnesses, and Antigravity wasn't checked to ignore Atlas's
  `atlas:mcpServers` key.
- In Claude Code, Atlas's servers come from a plugin, so their tools are named
  `mcp__plugin_atlas-mcp_<server>__<tool>`, not `mcp__<server>__<tool>`; permission rules
  or prompts naming the old form need updating.
- A server the owner also set up by hand is only reported: the owner must remove their
  copy themselves (Claude Code otherwise runs both). Atlas never writes `~/.claude.json`.
- `mcp.toml` has no editor in the hub yet; the MCP page is still a placeholder while its
  design is prototyped. The hub's catalog already reads the servers (`Catalog::mcp_servers`).
