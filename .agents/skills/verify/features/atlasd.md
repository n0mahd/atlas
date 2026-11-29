# atlasd (apply, dry run, hand edits kept, every harness)

atlasd pulls the latest signed update, checks it, fetches the pinned trees and writes only
the entries it manages in each present harness (decisions 0020, 0023, 0026, 0028).

## Routes
- `POST /api/pair`
- `GET /api/release`
- `POST /api/report`
- `GET /machines`

## Sub-features
- `atlasd pair <hub> <code> --machine NAME` (config mode 600), `atlasd run --dry-run`
  (changes no agent's files; before the first run it fetches the knowledge and public
  skills copies, Atlas's own, and shows the whole first plan, the same steps the run then
  takes), `atlasd run`, `atlasd status` (hub, machine, last applied update, trusted
  passkeys, plan).
- Atlas's copies (`~/.local/share/atlas/sources/*`) are read-only after every run, files
  and folders: an edit, new file, rename or delete through a skill or `AGENTS.md` link
  fails. Anything that differs from the commit last checked out there (`refs/atlas/applied`:
  an edit, a new or odd-named file, a commit or a staged file made in the copy) is kept under
  `~/.local/state/atlas-client/replaced/<date>/` before a fresh tree is checked out, named as
  "Kept N files edited on this machine in Atlas's copies before updating them: …" in the
  output and summary, and in the report (`kept`, at most 50; `kept_edits`, the last seven
  days). A dry run says "would keep …". A link there refuses the update with the command
  that removes it. One pass at a time (`<sources>/.lock`, waiting up to 2 s); a stale git
  lock (any `*.lock` in a copy's `.git`) is cleared; each pass first puts back a copy an
  interrupted update left aside, even when the hub can't be reached. Entries git was told
  to hide (assume-unchanged, skip-worktree), a commit in a copy an older atlasd made, and a
  save into the old tree during the update are kept too; a mode-only change isn't an edit.
  A copy partly removed by hand refuses with the command that finishes removing it. A
  failed checkout keeps what was saved in its sealed new tree; an interrupted checkout is
  undone at the next pass (offline too) into the very tree it replaced, the recorded commit
  included; an old tree left for the owner is said once and carried in
  every report with a quoted `chmod -R u+w … && rm -rf …`; three busy runs in a row reach
  the report.
- A settings file saved between planning and writing is left as it is ("it changed since
  the plan was made, … the next run plans again"); the next run writes Atlas's entries
  beside the saved setting.
- The plan names what goes: lines `~/.claude/CLAUDE.md` loses ("removing 1 line: `…`"),
  a hand-made hook an Atlas hook replaces, a whole-file re-format; each keeps a copy, as
  do in-place edits of `~/.codex/config.toml` and `opencode.jsonc`. Only the import of the
  store's `AGENTS.md` (or an adopted folder's own) is Atlas's; the owner's other imports stay.
- What a stopped run left (`.<name>.atlas-<pid>-<n>`) is reported, never touched.
- A harness counts as present when its folder exists (`Layout::marker`): `~/.claude`,
  `~/.codex`, `~/.config/opencode`, `~/.pi/agent`, `~/.gemini`, `~/.config/amp`,
  `~/.config/muse`, `~/.grok`.
- Skill links in one folder per harness, in layout order: `~/.claude/skills`,
  `~/.agents/skills` (Codex), `~/.pi/agent/skills`, `~/.gemini/config/skills`; OpenCode,
  Amp, Muse and Grok Build read an already linked folder and get none of their own.
- Instructions: `@<copy>/AGENTS.md` appended once to the owner's `~/.claude/CLAUDE.md`;
  links for `~/.codex/AGENTS.md`, `~/.config/opencode/AGENTS.md`, `~/.pi/agent/AGENTS.md`,
  `~/.gemini/config/AGENTS.md`, `~/.config/amp/AGENTS.md`, `~/.config/AGENTS.md`,
  `~/.config/muse/AGENTS.md`, `~/.grok/AGENTS.md`.
- Hooks: a `# atlas:<name>` matcher group in `~/.claude/settings.json` and
  `~/.codex/hooks.json`; an `atlas:<name>` key in `~/.gemini/config/hooks.json`;
  `~/.grok/hooks/atlas.json` only when Claude Code isn't set up; none for Muse, OpenCode, Pi.
- Subagents: `~/.claude/agents/<name>.md` links (Claude Code only).
- Owner's files kept: settings.json minus Atlas's group is byte-for-byte the owner's;
  owner keys in Antigravity's hooks.json, Grok's own hook files, Muse settings, OpenCode
  `opencode.jsonc` (comments), Codex `config.toml` unchanged; an own skill folder at a
  managed name stays and is reported.
- Idempotent second run; drift (a removed link) shows in a dry run and is repaired by a run.
- Hub down: files and state unchanged, "couldn't reach the hub (...); harnesses keep using
  the local copies (release N)", exit 0; after the hub is back the next run applies.
- Reports: the Machines page shows each present harness's counts and the client's update.

## How to get to it (owner's view)
Machines → Pair → run the command on the machine; then `atlasd run`. Status shows on the
Machines page after each run.

## Journeys
`e2e/journeys/distribute/atlasd.spec.mjs`:
- laptop: pair, dry run, run, status: every harness gets its files and the owner's stay
- harnesses that read both Claude's and Codex's folders see each skill once
- box: only Codex, OpenCode and Grok Build; Grok gets its own hook file
- hub down: harness files stay, atlasd says why, and recovers when the hub is back

## Evidence
- Files under `<world>/machines/{laptop,box,laptop-offline}`: the links, `CLAUDE.md`, hook
  files, owner files compared byte for byte; `atlasd output` attachments.
- Screenshots: machines: laptop reported, laptop one update behind, box reported,
  machines after the hub came back, skill counts per harness.

## Gaps
- Host-scoped memory: atlasd places no memory (decision 0008: memory goes straight to git);
  the journey only checks `memory/hosts/laptop/` arrives in the pinned knowledge copy.
- A dry run plans an existing copy as it stands, so it can't preview the files of a new
  update until a real run has checked that update out.
- Kept edits and the read-only copies are covered by `crates/atlas-client/tests/`
  (`nothing_lost.rs`, `copies.rs`, `kept_before_update.rs`), not yet by a journey.
- Release refusal paths (bad signature, rollback, tree mismatch, key rotation) are covered
  by `crates/atlas-client/tests/run.rs`, not by a journey: they need a forged release.
- `adopt` roots (taking over links an older script made) aren't driven end to end.

## Gotchas
- Use the async `atlasd(m, args)` from `e2e/lib/distribute.mjs`, not `machine().atlasd`.
- Sessions live in the hub's memory: after `stopHub`/`startHub`, sign in again.
- With Claude Code and Codex both present, the multi-folder harnesses count every skill
  twice on the Machines page (the bug journey above).
