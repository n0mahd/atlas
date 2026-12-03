# Subagents

## Routes
- `GET /subagents`
- `GET /subagents/new`
- `POST /subagents/new`
- `GET /subagents/{name}`
- `GET /subagents/{name}/edit`
- `POST /subagents/{name}/edit`
- `POST /subagents/{name}/delete`
- `POST /import/subagent` (Bring into Mixtape; with `theirs=1`, Take this machine's after Compare)
- `POST /import/subagent/keep` (Leave it outside)
- `GET /import/subagent/compare`

## Sub-features
- Store: `<knowledge>/agents/<name>.md` (the seed has `agents/reviewer.md`), linked by
  mixtaped into `~/.claude/agents` (decision 0028). An own file there that holds exactly
  Mixtape's bytes becomes the link (`FileToLink` without a copy); one that differs stays and
  is reported.
- **Skills → Subagents**: the Skills toolbar's **Subagents N** link opens a sub-page of
  Skills (back button, no stripe; the rail keeps its five stripes). **In Mixtape** lists
  each definition with its description, or its problem with the red "!" (a link, a bad
  frontmatter, a name that isn't the file's); **Outside Mixtape** lists regular `*.md`
  files in Claude Code's `~/.claude/agents` on the hub's machine: New (Bring into Mixtape),
  Same (nothing to do; mixtaped swaps it for the link), Differs (Compare, then Take this
  machine's or Keep Mixtape's), Blocked (the reason). Leave it outside records
  `subagent:~/.claude/agents/<file>` in `[keep]` and hides it. Both sections fold.
- **A definition's page**: the description as the lede, the prompt (sanitised markdown),
  facts (Agents, other frontmatter keys such as tools and model, File, Links), the pencil
  to edit and **Delete subagent** (signed in).
- **New subagent**: name (slug, not `new`) and one-line description; the file starts with
  frontmatter and a starter prompt; one commit, then the definition's page.
- **Edit**: the whole file in the editor. Saved only when the frontmatter parses, its
  `name` is the file's and it has a description (256 KB, UTF-8); a change made meanwhile
  refuses ("changed since you opened it").
- Every change is one Knowledge commit through `mixtape-web::change` (passkey session,
  CSRF), and with Save sends on, an update in the same tap.

## How to get to it (owner's view)
Rail **Skills** → toolbar **Subagents** → **New subagent**, a row, or an outside row's
drawer.

## Journeys
None in `e2e/` yet. Driven over HTTP in `crates/mixtape-web/tests/hooks_subagents.rs`: list,
create, view, edit (and a stale or bad save refused), delete, bring in, compare and take
theirs, leave outside, signed-out and CSRF refusals. mixtaped's adoption of an identical
file: `crates/mixtape-client/tests/run.rs`
`an_own_subagent_file_identical_to_mixtapes_becomes_its_link`.

## Evidence
Screenshots of the list (both sections), a definition's page, New subagent and the editor,
light and dark, desktop and phone. Commits "Create subagent <name> in Mixtape", "Edit
subagent …", "Delete subagent …", "Bring subagent <name> into Mixtape from
~/.claude/agents/<file>", "Leave ~/.claude/agents/<file> outside Mixtape".

## Gaps
- No browser journey yet; the HTTP tests above drive the routes.
- Only Claude Code has an `agent_dir`; other harnesses' subagents wait on their formats.
- Outside Mixtape reads only the hub's machine.

## Gotchas
- `/subagents/new` shadows a definition named `new`, so New subagent refuses that name.
- The list reads the store directly (not the 3-second snapshot), so a change shows at once.
