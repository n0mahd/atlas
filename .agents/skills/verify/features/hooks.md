# Hooks

## Routes
- `GET /hooks`
- `POST /hooks/{scope}/{name}/delete`

## Sub-features
- **In Atlas**: each `hooks/<name>/hook.toml` with description, event in words,
  "Script missing" flag, and a drawer with scope, tools (matcher), runs (script · timeout),
  agents, file, and inline **Delete hook** confirmation (when signed in, removes the hook's
  folder in one commit and sends an update).
- **Outside Atlas**: hooks found in agents' own configs on the hub machine (e.g. Claude
  Code's `~/.claude/settings.json`) that Atlas doesn't hold yet (one brought in is no
  longer listed), with the
  agent's mark, command, event · matcher, config path and timeout; "No agent on this
  machine has hooks of its own." when none.
- Both sections fold from their header and stay folded for the visit.
- No editor.

## How to get to it (owner's view)
Rail **Hooks** → expand a row → **Delete hook** → **Delete** (signed in).

## Journeys
`e2e/journeys/catalog/hooks.spec.mjs`:
- hooks in Atlas show their manifest; none outside
- a hand-made agent hook shows outside Atlas
- signed out, an Atlas hook has no Delete hook
- Delete hook in its drawer removes it from Atlas in one commit (through Check before
  sending, as every hook change)

`e2e/journeys/catalog/folds.spec.mjs`:
- Hooks: In Atlas and Outside Atlas fold on their own and stay folded

## Evidence
Screenshots of both sections and the open drawers; the title counts
("1 in Atlas · 1 outside"). Delete hook: one Knowledge commit "Delete hook no-rm in Atlas"
removing `hooks/no-rm/hook.toml` and `check.sh`, the folder gone, Knowledge's remote at
that commit (sent), the flash "Removed from Atlas…" and "0 in Atlas".

## Gaps
- Editing hooks, project hooks (`.agents/hooks`) and the "Script missing" flag aren't
  driven (no seeded broken hook). **Bring into Atlas** and **Bring all in** are driven in
  `import.md`.
- What atlasd installs from a hook is the client area's journey.

## Gotchas
- An Atlas hook's drawer holds the Delete hook `<summary>`: open the row with
  `:scope > summary`, not the first summary inside.
- The outside-hook journey writes `~/.claude/settings.json` in the hub's sandbox home and
  removes it; wait 3 s for the hub's cache either side.
