# Harness facts

What `src/lib.rs` (`LAYOUTS`) and the formats in `src/hooks/` rely on, and where each
fact comes from. Home paths are relative to `$HOME`.

- `verified`: checked on an installed copy of the harness (its own config files, the
  strings and embedded docs in its binary, or behaviour seen in a session).
- `docs`: taken from the harness's documentation only.

Checked 2026-11-27 against Claude Code 2.1.332, Codex CLI 0.172.0, Antigravity CLI
1.5.18, Muse Code 1.4.25 (decision 0021) and Grok Build 1.0.92 (decision 0022). Amp needs a
sign-in to run, so its rows are `docs`. OpenCode and Pi were not installed on the machine
used, so their rows are `docs`.

| Harness | Skills | Instruction file | Hooks |
|---|---|---|---|
| Claude Code | `.claude/skills` · verified | `.claude/CLAUDE.md`, with `@<path>` imports · verified | `.claude/settings.json` key `hooks` · verified |
| Codex | `.agents/skills`, `.codex/skills` · verified | `.codex/AGENTS.md` · verified | `.codex/hooks.json` · verified (file); format and events · docs |
| OpenCode | `.config/opencode/skills`, `.claude/skills`, `.agents/skills` · docs | `.config/opencode/AGENTS.md` · docs | none in a config file: JS/TS plugins in `.config/opencode/plugins/` · docs |
| Pi | `.pi/agent/skills` · docs | `.pi/agent/AGENTS.md` · docs | none in a config file: TypeScript extensions in `.pi/agent/extensions/` · docs |
| Antigravity | `.gemini/config/skills`, `.gemini/antigravity-cli/skills` · verified (first), T3 driver (second) | `.gemini/config/AGENTS.md` · verified | `.gemini/config/hooks.json` · verified |
| Amp | `.config/agents/skills`, `.agents/skills`, `.config/amp/skills`, `.claude/skills` · docs | `.config/amp/AGENTS.md` and `.config/AGENTS.md` · docs | none in a config file: TypeScript plugins in `.config/amp/plugins/` · docs |
| Muse | `.config/muse/skills`, `.agents/skills`, `.claude/skills`, `.codex/skills` · verified | `.config/muse/AGENTS.md` · verified | `.config/muse/settings.json` key `hooks`, Claude Code's shape · verified |
| Grok Build | `.grok/skills`, `.agents/skills`, `.claude/skills`, `.cursor/skills` · verified | `.grok/AGENTS.md` (also `.grok/Agents.md`, `.grok/CLAUDE.md`, `.grok/rules/*.md`, `.claude/CLAUDE.md`, `.claude/rules/*.md`) · verified | `.grok/hooks`, a folder of `*.json` files in Claude Code's shape; also runs `.claude/settings.json` hooks · verified |
| T3 Code | none: runs the harnesses above and reads their files | none | none |
| Herdr | none: a terminal workspace that runs other harnesses | none | none of its own; `herdr integration install` adds status hooks to other harnesses · verified |

## Slash commands and subagents

What `LAYOUTS` (`command_dirs`, `agent_dirs`) and `src/commands.rs` rely on. Checked
2026-11-28 against Claude Code 2.1.332, Codex CLI 0.172.0, OpenCode 2.4.2, Pi 1.7.0,
Antigravity CLI 1.5.19, Amp 0.0.1795867242, Muse Code 1.4.25 and Grok Build 1.0.92, each
with a throwaway home holding probe files (real files and links) unless the row says
otherwise. Home folders, in the harness's own order.

| Harness | Slash commands | Subagents |
|---|---|---|
| Claude Code | `.claude/commands`, one `<name>.md`: frontmatter `description`, `argument-hint`, `allowed-tools`, `model`, `disable-model-invocation`; the body takes `$ARGUMENTS`, `$ARGUMENTS[N]`, `$N`, and runs each `` !`command` `` before the prompt when `allowed-tools` lets it · verified (binary strings and embedded docs) | `.claude/agents`, one `<name>.md`: frontmatter `name`, `description`, `tools`, `model`, `permissionMode`, `hooks`, …; the body is the prompt · verified (binary strings); docs (code.claude.com/docs/en/sub-agents) |
| Codex | none: custom prompts (`~/.codex/prompts`) have no loader in 0.167.0 to 0.172.0; skills replaced them · verified (binaries) | `.codex/agents`, one `<name>.toml` with `name`, `description` and `developer_instructions` (each required, non-empty); a linked file loads, a `.md` there doesn't · verified (`codex debug prompt-input` lists the roles in its spawn tool) |
| OpenCode | `.config/opencode/commands` (also `command/`, nested folders): frontmatter `description`, `agent`, `model`, `subtask`; the body is the template, with `$ARGUMENTS`, `$N` and `` !`command` `` (its output is put in) · verified (binary: the scan pattern, which follows links, and the field schema); not seen listed, as 2.4.2's API listed no commands in a throwaway home | `.config/opencode/agents` (also `agent/`), one `<name>.md`: frontmatter `description`, `mode: subagent`; the body is the prompt. A linked file loads; a Claude-format file with `tools: Read, Grep` or `model: sonnet` is dropped without a word · verified (`opencode debug agents`) |
| Pi | `.pi/agent/prompts`, direct `<name>.md` children: frontmatter `description`, `argument-hint`; `$N`, `$@`/`$ARGUMENTS`, `${1:-default}`. A linked file loads and Claude's other keys are ignored · verified (`get_commands` over `pi --mode rpc`; docs shipped with 1.7.0) | none of its own: only an example extension reads `.pi/agent/agents` · verified (shipped docs) |
| Antigravity | none: workflows (`.gemini/config/global_workflows/*.md`) are deprecated and migrated to skills · verified (docs embedded in the binary) | not written: custom agents are an `agent.md` per folder (a project's `.agents/agents/<name>/agent.md`, or `agents/<name>.md` in a plugin) with `name`, `description`, `subagent`, `mainAgent` and `tools` in its own tool names; the home folder couldn't be confirmed (`agy agents` needs a sign-in) · verified (binary strings), home unconfirmed |
| Amp | none: commands come only from TypeScript plugins (`registerCommand`) · verified (binary) | none: custom agents come only from plugins · verified (binary) |
| Muse | not written: custom commands appear inside plugin bundles (`commands/<name>.md`); no home folder for them in 1.4.25 · verified (binary), home unconfirmed | not written: agent definitions must be reviewed before they are active, and no home folder was found · unconfirmed |
| Grok Build | `.grok/commands`, `.agents/commands`, `.claude/commands`, `.cursor/commands`, in Claude Code's format (listed as user-invocable skills); links load; `.grok/prompts` and `.codex/prompts` aren't read · verified (`grok inspect --json`) | `.grok/agents`, `.claude/agents`, in Claude Code's format; links load; `.agents/agents` and `.cursor/agents` aren't read · verified (`grok inspect --json`) |
| T3 Code, Herdr | none: hosts | none: hosts |

What Mixtape does with these (decision "Slash commands and cross-agent subagents"):

- A command or subagent is kept once, in Claude Code's format, at
  `<knowledge>/commands/<name>.md` and `<knowledge>/agents/<name>.md`. Where a harness reads
  that format (Claude Code, Grok Build, and Pi for commands), mixtaped links the store file.
  Otherwise `mixtape_harness::commands` renders the harness's own file, mixtaped writes it to
  its own folder (`~/.local/share/mixtape/sources/rendered/`) and links that, so every entry
  Mixtape makes in a harness folder is a link into its own folders, as for skills.
- Rendering keeps only what carries over exactly. OpenCode gets `description` and the
  body; Codex gets `name`, `description` and the body as `developer_instructions`. A
  subagent whose `tools` limit it isn't rendered for OpenCode or Codex (their tool names
  differ, and dropping the limit would give it every tool); `model` is dropped (each
  harness names models its own way). What isn't rendered is reported.
- Folders are picked by `mixtape_harness::placement::solve`, as for skills: Grok Build reads
  Claude Code's folders, so one link can reach both. No harness has a per-command or
  per-subagent off switch, so an agent that reads a wanted agent's only folder is
  reported as stuck on.

## MCP servers

What `src/mcp/` writes for the local (stdio) servers in `<knowledge>/mcp.toml` (decision
0055). Paths are relative to `$HOME`. Mixtape writes a harness's file only when the harness
is set up for the login.

| Harness | File | Shape | Mixtape's entries | Source |
|---|---|---|---|---|
| Claude Code | `.claude/skills/mixtape-mcp`, a plugin folder Mixtape owns: `.claude-plugin/plugin.json` and `.mcp.json` | `{"mcpServers": {"<name>": {"type": "stdio", "command", "args", "env"}}}` | the whole folder; `plugin.json` names it `mixtape-mcp` with Mixtape's description, version `"<n>.0.0"` | verified (`e2e/lib/mcp-probe.mjs`, Claude Code 2.1.332): `claude -p /context` lists the plugin `mixtape-mcp@skills-dir` at version 1.0.0, the server `plugin:mixtape-mcp:<server>` connected, and the tool `mcp__plugin_mixtape-mcp_<server>__<tool>` |
| Codex | `.codex/config.toml` | `[mcp_servers.<name>]` with `command`, `args`, and `[mcp_servers.<name>.env]` | header lines end `# mixtape:<name>`, and mixtaped's record `~/.local/state/mixtape-client/codex-mcp.json` (name → what it wrote) | verified (`e2e/lib/mcp-probe.mjs`, Codex 0.172.0): `codex mcp list` lists the table; `codex mcp add` keeps its command, args and env but drops the `# mixtape:` comments and any unknown key, so the record is what keeps it Mixtape's, and mixtaped puts the mark back |
| OpenCode | `.config/opencode/opencode.jsonc` (never `opencode.json`, which OpenCode rewrites) | `"mcp": {"<name>": {"type": "local", "command": [cmd, ...args], "environment", "enabled": true}}` | one line each, ending `// mixtape:<name>` | docs (opencode.ai/docs/mcp-servers); not run |
| Pi | `.pi/agent/mcp.json` | `{"mcpServers": {"<name>": {"command", "args", "env"}}}` | names listed under top-level `"mixtape:mcpServers"` | verified (`e2e/lib/mcp-probe.mjs`, Pi 1.7.0): `pi mcp list` lists the server with the extra key present, and `pi mcp add` keeps the key |
| Antigravity | `.gemini/config/mcp_config.json` (may exist as an empty file, read as `{}`) | `{"mcpServers": {"<name>": {"command", "args", "env"}}}` | names listed under top-level `"mixtape:mcpServers"` | verified (`e2e/lib/mcp-probe.mjs`, Antigravity CLI 1.5.19): `agy mcp list` lists the server with the extra key present, and `agy mcp add` keeps the key (reordering keys) |
| Amp | later: `amp.mcpServers` in `.config/amp/settings.json` | `{"<name>": {"command", "args", "env"}}` | not written yet | docs |
| Muse | later: `mcpServers` in `.config/muse/settings.json` | Claude Code's `mcpServers` shape | not written yet | verified (file) |
| Grok Build | later: `[mcp_servers.<name>]` in `.grok/config.toml` | Codex's shape | not written yet | verified (file) |

Hub and remote servers (`kind = "hub"` and `"remote"`) reach an agent as the hub's
gateway, `<hub>/gateway/<name>`, with this login's gateway token read from a file mixtaped
keeps in `~/.local/state/mixtape-client/gateway/` (0600): never the token itself, never an
upstream key. Only agents that read a token from a file get them.

| Harness | Entry | Token from | Source |
|---|---|---|---|
| Claude Code | `{"type": "http", "url", "headersHelper": "cat '<…>/headers.json'"}` | `headers.json`, `{"Authorization": "Bearer <token>"}` | verified (`claude mcp list`, Claude Code in a throwaway HOME against a local server that logs headers): connected, `Authorization: Bearer <token>` sent |
| OpenCode | `{"type": "remote", "url", "headers": {"Authorization": "Bearer {file:<…>/token}"}, "enabled": true}` | `token` | verified the same way: the server saw `Authorization: Bearer <token>` |
| Pi | `{"url", "headers": {"Authorization": "!cat '<…>/auth'"}}` | `auth`, `Bearer <token>` | verified the same way (`pi mcp list`: connected, one tool) |
| Codex, Antigravity | none | they take a bearer token only from their environment or written inline | checked with `codex mcp add --help` and `agy mcp add --help` |

Notes behind the table:

- Claude Code keeps user MCP servers in `~/.claude.json`, which it rewrites constantly, so
  an outside edit there is lost. Mixtape never writes that file. It only reads its top-level
  `mcpServers`: a server of the same name set up there by hand is reported ("also set up
  by hand in Claude Code; remove it there to avoid duplicates"), since the plugin's copy
  has other tool names and both would run.
- The plugin folder sits in `.claude/skills` but holds no `SKILL.md`, so no harness that
  reads that folder takes it for a skill; mixtaped's skill links and the hub's harness scan
  skip it by name. `plugin.json`'s `version` goes up by one whenever the server list
  changes. A folder of that name that isn't Mixtape's (another `plugin.json`, or other
  files) is reported and left alone.
- Every format keeps the owner's entries. One with the same name as a Mixtape server stays
  as it is, gets no Mixtape copy beside it, and is reported. OpenCode's `opencode.json` is
  also read for such names, since OpenCode merges it with the `.jsonc`.
- `~/` and `$HOME/` at the start of a command, an argument, an env value or a `requires`
  path become the login's home when mixtaped writes the entry; nothing else is expanded.

## Hook formats

| Harness | Shape | Mixtape's entries | Events (Mixtape → harness) |
|---|---|---|---|
| Claude Code | `hooks → Event → [{matcher, hooks: [{type, command, timeout}]}]` | handler `command` ends in the shell comment `# mixtape:<name>` | session-start → `SessionStart`, user-prompt → `UserPromptSubmit`, pre-tool-use → `PreToolUse`, post-tool-use → `PostToolUse`, stop → `Stop` |
| Codex | same as Claude Code | same as Claude Code | same names as Claude Code |
| Muse | same as Claude Code | same as Claude Code | same names as Claude Code |
| Grok Build | same as Claude Code, one or more files per folder; `type` may also be `http` with a `url` | `.grok/hooks/mixtape.json`, holding only hooks Claude Code's copy doesn't already bring (decision 0026) | Claude Code's names plus `SessionEnd`, `PostToolUseFailure`, `PermissionDenied`, `StopFailure`, `Notification`, `SubagentStart`/`Stop`, `PreCompact`/`PostCompact` |
| Antigravity | `{"<hook name>": {Event: [...]}}`; tool events use matcher groups, others list handlers directly | top-level key `mixtape:<name>` | session-start, pre-tool-use, post-tool-use, stop; user-prompt has no equivalent and is skipped |

Notes behind the table:

- Claude Code runs a `command` without `args` through `sh -c` ("shell form"), so a
  trailing `# …` is a comment. Its docs list the handler fields (`type`, `command`,
  `args`, `shell`, `timeout`, `if`, `statusMessage`, `once`, …) but don't say whether
  unknown keys are accepted, and an invalid entry is skipped with a Settings Warning,
  so Mixtape adds no extra keys. Source: code.claude.com/docs/en/hooks and /settings.
- Codex reads `$CODEX_HOME/hooks.json` (also `[hooks]` inline in `config.toml`; Mixtape
  uses the JSON file only). Hooks not from managed config must be trusted before they
  run; the trust record is a hash under `hooks.state` in `config.toml`, so a changed
  Mixtape hook needs the user to trust it again. Source: learn.chatgpt.com/docs/hooks
  (formerly developers.openai.com/codex/hooks) and the 0.172.0 binary.
- Antigravity runs `command` via `sh -c`, with timeout in seconds (default 30). Its
  hook stdin/stdout payloads are camelCase protojson, not Claude Code's, so a script
  written for one harness doesn't necessarily work in the other. Its tool names differ
  too (`run_command`, not `Bash`), so a Claude-style matcher won't match there. Source:
  the docs embedded in the 1.5.18 binary.
- Grok Build: every path above is from `grok inspect --json` on 1.0.92 with a throwaway
  home holding probe files (linked skill folders and a linked `AGENTS.md` included), plus
  the user guide it unpacks into `~/.grok/docs/` and docs.x.ai/build. It reads no
  `~/.grok/GROK.md`, `~/.codex/skills` or `~/.config/agents/skills`. Project skills,
  instructions and hooks load only once the folder is trusted (`~/.grok/trusted_folders.toml`).
  Hook `timeout` is in seconds, default 5; Claude tool names in a `matcher` are mapped to
  Grok's. Whether it expands Claude's `@<path>` imports was not established, as that needs
  a signed-in session; its docs don't mention them.

## Skill switches

What `src/switches/` writes so an agent that reads a skill's folder leaves the skill
alone (decision 0027). Paths are relative to `$HOME` (home) or the repo root (repo); where
two files are listed, they are in the agent's precedence order: the first that exists is
edited, and the first is created when neither does (`SwitchFile::create`). "T3" is
the owner's T3 Code (`apps/server/src/skills/*SkillSettings.ts`, branch
`feat/skills-instructions`), which checked these against the CLIs it names.

| Harness | File | Setting | Mixtape's entries | Source |
|---|---|---|---|---|
| Claude Code | home `.claude/settings.json`; repo `.claude/settings.local.json` | `"skillOverrides": {"<folder name>": "off"}` | names listed under top-level `"mixtape:skillOverrides"` | verified: `claude doctor` on 2.1.332 accepts the extra key, reads the repo's local file and rejects a value outside `on`, `name-only`, `user-invocable-only`, `off`; docs (skills, settings); T3 |
| Codex | home `.codex/config.toml`, for home and project skills alike | `[[skills.config]]` with `path = "<dir>/SKILL.md"` (or, home only, `name = "<name>"`) and `enabled = false` | header line ends `# mixtape:<name>` | verified: 0.172.0 app-server `skills/list` with a throwaway `CODEX_HOME` |
| OpenCode | home `.config/opencode/opencode.jsonc`, else `.config/opencode/opencode.json`; no repo file | `"permission": {"skill": {"<name>": "deny"}}` | entry line ends `// mixtape:<name>` | verified: `opencode debug config` on 2.4.2 with a throwaway home reads Mixtape's edited `.jsonc` golden file and a `.json` Mixtape created, comments and all, with the rules in file order, and leaves both files as they were; OpenCode source (`config/config.ts`, `config/paths.ts`, `config/parse.ts` at 4ac0d9c3d1); docs (opencode.ai/docs/skills); T3 checked opencode 1.18.31 |
| Pi | home `.pi/agent/settings.json`; no repo file | `"skills": ["-skills/<name>/SKILL.md"]` | names listed under top-level `"mixtape:skills"` | Pi source (`core/package-manager.ts`, `core/settings-manager.ts` at 43d3763991); docs (pi.dev/docs/latest/settings); T3. Not run: Pi isn't installed here |
| Antigravity, Amp, Muse, Grok Build | none | no per-skill setting in their docs (T3 found the same for Antigravity and Grok) | reported as `stuck_on` | docs; T3 |

Every format marks Mixtape's entries in the file itself, so mixtaped needs no record of its
own of what it switched off, and an owner's entry made before Mixtape wanted the same skill
off is never taken for Mixtape's. An entry of the owner's
for a skill, on or off, is left as it is and Mixtape adds none beside it.

Notes behind the table:

- Claude Code names a skill by its folder, not the `name` in its header (T3, checked on
  the CLI). Its settings files are strict JSON (docs: "a `//` comment or a trailing comma
  is a syntax error"), which is why Mixtape can't mark an entry with a comment and keeps a
  list instead. One unknown value makes Claude drop the whole `skillOverrides` map, so
  Mixtape refuses a file holding one. Not verified: that Claude Code keeps the extra key
  when it rewrites a settings file itself (the `/skills` menu writes
  `.claude/settings.local.json`); if it ever drops it, Mixtape's entries read as the
  owner's and stay off until removed by hand.
- Codex, checked on 0.172.0 with a throwaway home: a path entry and a name entry each
  switch the skill off; a `path` through a link to the skill's real folder works (Codex
  resolves it); its own `skills/config/write` keeps the `# mixtape:` header comments. The
  last entry naming a skill wins (T3). A project's `.codex/config.toml` is not read for
  skill rules in an untrusted project (T3), so a project's skills are switched off by
  their absolute path in the home file. A name entry would switch off every skill of that
  name, so Mixtape writes one only for a home skill whose path it wasn't given. Home and
  project switches share the file, so it is rendered once with every skill off there,
  each a `SwitchOff` carrying the `SKILL.md` path Codex loads: Mixtape's tables are told
  apart by exact path (or name), so two projects' `deploy`, or a global one and a
  project's, are switched separately. An owner's `path` entry covers only the skill at
  that exact path; an owner's `name` entry covers every skill of that name.
- OpenCode reads `opencode.json` and `opencode.jsonc` as JSONC (comments and trailing
  commas allowed), in the global folder `config.json`, `opencode.json`, then
  `opencode.jsonc`, merging `permission` objects; rules are evaluated last-match-wins
  (T3, from `permission/index.ts`), so Mixtape adds its entries at the end. OpenCode creates
  `opencode.jsonc` for a new global config, edits a `.jsonc` in place (keeping comments)
  but rewrites a global `.json` with `JSON.stringify` when it saves settings itself;
  that would drop Mixtape's `// mixtape:` marks, leaving its entries to read as the owner's.
  So Mixtape edits the `.jsonc` when both exist (it is merged last, so its rules win) and
  creates a `.jsonc` when neither does.
  It adds a `$schema` line to any config file lacking one, so a file Mixtape creates
  already has it, after a comment saying Mixtape made it. The rule key is the `name` in
  the skill's header, not its folder (T3). A repo's `opencode.json` is usually tracked
  and shared, so Mixtape writes no repo file.
- Pi applies the global `skills` list to skills found in `~/.pi/agent/skills` and
  `~/.agents/skills`, matching an exact `-`/`+` entry against the skill's `SKILL.md` or
  folder, relative to either base or absolute; `-` beats `+`. It reads the file with
  `JSON.parse` and, when saving, rewrites only the fields it changed, keeping other keys.
  `PI_CODING_AGENT_DIR` moves the folder (not handled by Mixtape). A repo's
  `.pi/settings.json` is usually committed, so Mixtape has no repo switch for Pi.

## Who reads which instruction file

What `src/readers.rs` (`READERS`) holds: the files each agent reads in a project's top
folder and in the login's home, and how it picks when several exist. **All**: every file
that exists loads. **First**: only the first existing name loads, so a later name is
skipped while an earlier one exists. Mixtape joins the global `AGENTS.md` at the home file
named under "Global joins" (a link, or for Claude Code an `@<path>` import). Claude Code's
`@path` import is the only one that inlines another file. Most selection rules come from
the owner's T3 Code table (`AgentInstructionFiles.ts`, T3 Code PR 17515), which cites each
agent's docs and source; marked here as `T3 table` with that source.

| Agent | Project files (in order) | Home files | Global joins | Source |
|---|---|---|---|---|
| Claude Code | All: `CLAUDE.md`, `.claude/CLAUDE.md`, `CLAUDE.local.md`; `AGENTS.md` and `.claude/AGENTS.md` only as its AGENTS.md setting says | `.claude/CLAUDE.md` | import | code.claude.com/docs/en/memory (T3 table); the setting verified in the 2.1.332 binary (below) |
| Codex | First: `AGENTS.override.md`, `AGENTS.md` | First non-empty: `.codex/AGENTS.override.md`, `.codex/AGENTS.md` | link | learn.chatgpt.com/docs/agent-configuration/agents-md and codex `core/src/agents_md.rs` (T3 table) |
| OpenCode | First: `AGENTS.md`, then `CLAUDE.md` | `.config/opencode/AGENTS.md`; without it, `.claude/CLAUDE.md` (imports not followed) | link | opencode.ai/docs/rules and `session/instruction.ts` (T3 table) |
| Pi | First: `AGENTS.override.md`, `AGENTS.md`, `AGENTS.MD`, `CLAUDE.md`, `CLAUDE.MD` | the same five names in `.pi/agent/` | link | pi `docs/configuration.md` and `core/resource-loader.ts` (T3 table) |
| Antigravity | All: `AGENTS.md`, `GEMINI.md`, `.agents/AGENTS.md`, `.agents/GEMINI.md` | `.gemini/config/AGENTS.md` | link | antigravity.google/docs/rules (T3 table); home file verified (above) |
| Amp | First: `AGENTS.md`, `AGENT.md`, `CLAUDE.md` | All: `.config/amp/AGENTS.md`, `.config/AGENTS.md` | link | ampcode.com/docs (AGENTS.md) · docs |
| Muse | First: `AGENTS.md`, `CLAUDE.md` | `.config/muse/AGENTS.md` | link | Muse Code 1.4.25 (names verified; that it picks the first is from its layout, not checked) |
| Grok Build | All, except files git ignores: `Agents.md`, `Claude.md`, `CLAUDE.md`, `CLAUDE.local.md`, `AGENT.md`, `AGENTS.md`, `.claude/CLAUDE.md`, `.claude/CLAUDE.local.md` | All: `.grok/AGENTS.md`, `.grok/Agents.md`, `.grok/CLAUDE.md`, and always `.claude/CLAUDE.md` | link | `grok inspect` on 1.0.92 (verified, above) and grok-build `xai-grok-config/src/compat.rs` (T3 table) |

Claude Code's AGENTS.md setting: `pluginConfigs["cc-plugin-agents-md@builtin"].options.instructionFiles`
in `~/.claude/settings.json` (ignored in project settings), one of `claude-md-or-agents-md`
(the default: AGENTS.md only where a project has no CLAUDE.md, `.claude/CLAUDE.md` or
`CLAUDE.local.md`), `claude-md-and-agents-md` (beside them), `claude-md` (never) and
`managed-only`. Before 2.1.285 the plugin was `agents-md@builtin`; later versions read
either, so Mixtape keeps a legacy entry that has a value in step. Claude Code reads AGENTS.md
at all from 2.1.277. Source: the T3 table's `ClaudeInstructionSetting.ts` (citing
code.claude.com/docs/en/memory, "Choose which instruction files load"); the plugin name,
the `instructionFiles` option and the four values verified in the strings of the Claude
Code 2.1.332 binary, which describes it as "AGENTS.md as project instructions: by default
loaded where the project has no CLAUDE.md; by its instructionFiles option, loaded beside
CLAUDE.md, left out, or with the project instructions dropped". The `@builtin` suffix is
from the T3 table only.

Not checked: whether Amp reads both of its home files (mixtaped links both, which would
load the global file twice), and whether Grok Build expands Claude's `@<path>` imports in
`~/.claude/CLAUDE.md` (the table assumes not, so Grok reaches Global only through a link).
