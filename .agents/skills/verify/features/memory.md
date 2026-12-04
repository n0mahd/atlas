# Memory

## Routes
- `GET /memory`
- `GET /memory/confirm`
- `POST /memory/bulk`
- `GET /memory/{name}`
- `POST /memory/{name}/delete`
- `GET /memory/{name}/edit`
- `POST /memory/{name}/edit`
- `POST /send/start`
- `POST /send/finish`

## Sub-features
- Content scanner (decision "Content scanner flags risky text without blocking"): a flagged note shows the red `!` and
  a few words on its row, and its page has the flag at the top of the margin with its lines
  behind an expand. Clean notes show nothing.
- List with htmx filters: text (name, description), Host (All Hosts / Shared / each host
  named in `metadata.host`), Kind tabs (all, user, feedback, project, reference, untyped);
  host-scoped notes show their host; "No note matches."; collapsible **In Mixtape** and
  **Outside Mixtape** sections.
- Select mode on the global Memory list (`/memory?select=1`, **Select** in the toolbar,
  **Done** to leave): checkboxes, **Select all** (then **Clear**), a live "N selected",
  and **Delete**, which posts `/memory/bulk` and lands on `/memory/confirm` listing the
  exact notes ("Delete 2 notes?", name and file each). Its **Delete 2 notes** posts with
  `confirmed=1`: one Knowledge commit "Delete 2 memory notes in Mixtape", sent; **Cancel**
  deletes nothing. A note git ignores is refused (its deletion couldn't be undone).
- A project scope lists Claude Code's per-repo notes ("No memory for this project yet."),
  without a host picker.
- Note page: description, kind, host, file, "Links to" (with "(no page yet)" for missing
  targets) and "Linked from"; `[[name]]` in the text becomes a link only when that note
  exists; inline **Delete note** confirmation for store notes (signed in only): one
  Knowledge commit "Delete memory <name> in Mixtape", sent; the page is then 404.
- Edit and Save store notes (including `memory/hosts/<host>/…`): one Knowledge commit
  `Edit memory <name> in Mixtape`, sent.

## How to get to it (owner's view)
Rail **Memory** → filters → a row → wiki links / aside links → pencil → **Save**.
A note's page → **Delete note** → **Delete**. Memory → **Select** → tick notes →
**Delete** → the confirm page → **Delete N notes**. A section's header folds it.

## Journeys
`e2e/journeys/catalog/memory.spec.mjs`:
- the list filters by text, host and kind
- a project with no notes says so
- wiki links resolve, navigate and show backlinks
- a host's note shows its host and file
- saving a note commits it to Knowledge, and new links show
- saving a host's note commits it under that host's folder

`e2e/journeys/catalog/memory-delete.spec.mjs` (four scratch notes added to the seed):
- Delete note on a note's page removes it in one commit
- Select, pick two, Delete: the confirm page lists exactly those, then one commit
- Cancel on the confirm page deletes nothing

`e2e/journeys/catalog/folds.spec.mjs`:
- Memory: In Mixtape folds, and filtering opens it again

## Evidence
Screenshots; git commit subject and path (`memory/verify-outcomes.md`,
`memory/hosts/laptop/disk.md`), text at HEAD. Deletes: the commit's subject and exactly the
deleted files, the files gone from disk and the other notes (and `memory/hosts/…`) kept,
Knowledge's remote at that commit (sent), and no commit before the confirm page's Delete.
Visual baselines for Memory with Select on and the confirm page.

## Gaps
- Per-repo agent notes (`~/.claude/projects/<repo>/memory`) are read-only and not seeded,
  so a project's notes list and its "<agent>'s notes" heading aren't driven.
- **Bring in** / **Bring all in** for Claude Code's per-repo notes are driven in
  `import.md`; bringing one in while background sync is unlocked sends it with no tap in
  `day-in-the-life/multi-machine-day.spec.mjs`.

- Claude Code notes another paired machine reports as not in Mixtape yet show only on
  Home's To review ("2 notes on laptop aren't in Mixtape yet", **Bring in** to
  `/memory#outside`), never on Machines (decision 0089). This page's Outside Mixtape lists
  only the hub's own notes, so a note that exists only on that other machine isn't listed
  there to bring in yet.

## Gotchas
- `memory/index.md` has no frontmatter and isn't listed as a note.
- The Kind tabs are radio inputs inside labels: click `label.tab`.
- Select's checkboxes sit outside the bulk form (`form="bulk"`); find them by their
  labels ("Choose scratch-b"). The confirm page's button names the count ("Delete 2 notes").
- A folded section stays folded for the browser tab (sessionStorage `mixtape.fold.<id>`),
  and the owner's page is shared by every journey on a worker: clear it after folding.
