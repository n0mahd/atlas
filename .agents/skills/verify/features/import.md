# Bring into Atlas and Tidy up

Skills, Claude's memory notes and hooks that agents have outside Atlas come into Atlas in
one click each, or all at once. Afterwards the agents point at Atlas and the outside copy
is gone (decision 0030, documents/skills.md).

## Routes
- `POST /import/skill`
- `POST /import/skill/theirs`
- `POST /import/skills`
- `POST /import/note`
- `POST /import/notes`
- `POST /import/hook`
- `POST /import/hooks`
- `POST /import/keep`
- `GET /import/compare`
- `GET /import/compare-copies`
- `GET /skills/tidy`
- `POST /skills/tidy`

## Sub-features
- **Bring into Atlas** per skill, note or hook, and **Bring all in** per kind: the item is
  copied into the Knowledge repo (a skill without the links inside it; a note byte for
  byte; a hook as a valid `hook.toml` and executable script) and committed once. atlasd
  then replaces the outside copy, keeping a copy of anything not byte-identical under
  `~/.local/state/atlas-client/replaced/<date>/`.
- A clash with an identical item in Atlas copies nothing; a different one shows
  **Compare** (`/import/compare`) and can take theirs (`/import/skill/theirs`).
- **Leave outside** (`/import/keep`): recorded in placements.toml `[keep]` and not offered
  again.
- **Tidy up** (`/skills/tidy`): duplicate copies across homes and repos, compared side by
  side (`/import/compare-copies`), fixed in one change with one commit per repo.
- Refusals: a dirty store, an unknown item, no session. Nothing is changed.

## How to get to it (owner's view)
Skills → "Outside Atlas" → **Bring into Atlas** / **Bring all in** / **Compare** /
**Leave outside**; Memory and Hooks have the same section. Skills → **Tidy up**.

## Journeys
Driven by HTTP tests through the router with real git (`crates/atlas-web/tests/import.rs`):
- a skill is copied and committed without the links inside
- home skills and Tidy count outside Atlas the same way
- an identical clash copies nothing; a different clash is compared and theirs can replace
  Atlas's
- Claude's notes come in byte for byte and identical ones are skipped
- a hook becomes a valid hook.toml and script
- left outside is recorded and not offered again
- changes are refused when the store is dirty or the item is unknown
- Tidy up commits once per repo

`e2e/journeys/catalog/import.spec.mjs` (on the hub's machine: Claude Code with a real
skill folder, a linked one, two hand-made Stop hooks and per-repo memory for shop; Codex
with a different copy of pdf-tools; Pi with lint-notes; `~/.agents` with scratchpad):
- Outside Atlas lists what agents have that Atlas doesn't; Bring into Atlas copies one
  into Global
- Compare shows both copies; Keep Atlas's changes nothing, Take this machine's replaces it
- Leave it outside records the item in [keep] and stops offering it
- Bring all in copies every skill left, a linked folder as real files
- a note, then all notes, come into memory/projects byte for byte
- Bring all in on Hooks brings every hand-made hook, through Check before sending
- bringing one hook in commits it as hook.toml and run.sh and stops at Check before
  sending
- a hook already brought into Atlas isn't offered again (`test.fail`, bug)
- Tidy up plans each change, compares copies, and runs as one commit per repo

atlasd's side (adoption, memory links, the replaced copies) is in `atlasd.md`.

## Evidence
Commits in the Knowledge repo (one per change), the files at `HEAD`, placements.toml
`[keep]`, and the outside copies left untouched by the hub. In the browser journeys also:
brought-in text equal to the original byte for byte, a linked skill copied as real files
(mode 100644), `memory/projects/shop/index.md` naming the hub, `hooks/<name>/run.sh` at
100755 and `hook.toml` with event, matcher, timeout and harnesses, the count of signed
updates (`releases/` in the hub's state) unchanged on Check before sending and one more
after Send, and Tidy up's `Tidy up: …` and `Tidy up shop: …` commits (Knowledge's no
later) with review dropped from shop and test-data moved to `.agents/skills`.

## Gaps
- **Bug** (journey "a hook already brought into Atlas isn't offered again"): after a hook
  is brought in, its hand-made original is still offered under Outside Atlas (Bring into
  Atlas, and counted for Bring all in) until atlasd replaces it; Bring all in then imports
  it again under a generated name (cargo fmt → `fmt`, then `claude-code-posttooluse`), so
  Atlas holds two hooks for one command.
- Not driven in a browser: Use this copy for a note whose store copy differs; Leave it
  outside for a note or a hook; bringing a skill into its project's `.agents/skills`; a
  folder holding links ("A copy leaves out …"); a hook that looks like it holds a secret;
  Tidy up's Turn back on, Leave outside and Later, and its refusal when an item has gone.

## Gotchas
- Bringing a hook in lands on `/send/review/<id>`: drive it with `manualReview(owner)`
  (and turn it off after), or `autoReview` sends it. Decision 0040 gates the signature,
  not git: Knowledge is already pushed when the page shows.
- Hand-made outside items written during a journey need `SNAPSHOT_TTL_MS` before the
  next page load.
- The hub never deletes the outside copy itself; atlasd replaces it on the machine after
  the update arrives.
