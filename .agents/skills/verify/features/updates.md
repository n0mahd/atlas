# Skill updates

Skills installed with `npx skills` (a `skills-lock.json` entry) are checked against their
GitHub source and updated in place (documents/skills.md).

## Routes
- `GET /skills/updates`
- `POST /skills/updates/check`
- `GET /skills/updates/all`
- `POST /skills/updates/all`
- `POST /skills/updates/auto`
- `GET /skills/{home}/{name}/update`
- `POST /skills/{home}/{name}/update`

## Sub-features
- **Check for updates**: one check at a time over every source; a page after a check asks
  GitHub nothing.
- Per skill: unedited skills update; edited ones merge; a clash is shown and nothing is
  written. The lock entry moves to the new folder hash; an execute-bit change counts.
- **Update all** (`/skills/updates/all`): batch preview classifying every updatable skill
  as Clean, Merged, Conflict (skipped), Flagged (content scanner flag or added/changed
  executable `0755` script, skipped for individual passkey review) or Error; applies Clean
  and Merged skills in one atomic commit per affected repo with stale-folder checks under
  the git lock.
- **Auto-update** (`POST /skills/updates/auto` + 6h hub background loop): settings live in
  `mixtape/placements.toml` (`[updates] auto-update-all` and per-skill `auto-update`).
  Strictly commits only unedited, clean, unflagged, non-executable updates with trailer
  `Mixtape-Change: auto-update`; edited, clashing, flagged or executable updates are held
  for owner review in Home's **To review**.
- **Add from GitHub** (`/skills/add-github`): parses `owner/repo` or `https://github.com/...`
  (with optional `/tree/<ref>`), discovers skills via `GitHub::list_tree`, refuses symlinks,
  submodules, unsafe slugs and oversized folders, runs the content scanner before adding,
  and installs into Global or a registered project in one atomic commit with v1.7.0 lock
  records.
- Project locks are written in the same project commit; the hub's global `.skill-lock.json`
  is updated atomically on disk after commit (creating parent `0700` dir, refusing symlinks).
- Rate limits say when to try again; redirects stay on the API's origin; a folder hash
  that doesn't add up is refused. A passkey session is needed.

- Update all's rows each have a tick (Clean and Merged, ticked by default); an unticked
  row still posts its pins without `s{i}` and is skipped. Conflict, Flagged and Error rows
  are disabled, with a pill and a **Review** link to the skill's own page.
- Home's To review lists each update the auto-update loop held ("Skill update X waits for
  you", the reason, **Review** to its update page).

## How to get to it (owner's view)
Skills → **Check for updates** → a skill with an update → **Update**.

## Journeys
Driven by HTTP tests through the router against a stand-in GitHub API with real git
(`crates/mixtape-web/tests/updates.rs`).

`e2e/journeys/catalog/updates.spec.mjs` drives the real hub binary against the stand-in in
`e2e/lib/github.mjs` (the hub's `HTTPS_PROXY` points at it; it answers only
`api.github.com`, with a throwaway CA in `SSL_CERT_FILE`, from a git repo in the world;
`acme/skills` has tone, layout and charts at v1 and v2):
- nothing is asked until Check for updates; a check lists the source once
- the preview shows each change and writes nothing; Update takes the new version
- an update to a skill the owner edited merges both edits
- a project skill's update commits the folder and its skills-lock.json to the project

## Evidence
Commits in the owning repo, the lock file at `HEAD`, and the stand-in's request log. In
the browser journeys: no request before the check, one tree listing per check, no
refused proxy target, `check.sh` still 100755, Knowledge's remote at the update, the
global lock (outside git) byte for byte unchanged, and shop's `computedHash` matching.

`e2e/journeys/distribute/background-sync.spec.mjs`:
- Auto-update: the default switch in Settings' Background sync commits
  `auto-update-all = true`; tone's drawer on Skills shows "On · follows the default", turns
  off as its own setting ("Off (override)") and goes back with **Use the default**
- Update all after a check: tone ticked with a Clean pill and the passkey note; Update
  selected commits "Update tone from acme/skills" (axe clean, no sideways scroll)
- Add from GitHub: Find, then Choose: tone "Already in Mixtape" and disabled, brief ticked
  and Clean, runner Flagged with its 0755 script and unticked, three `pin` inputs; Add
  selected commits only brief

`e2e/journeys/day-in-the-life/updates-fringe-cases.spec.mjs` (acme/skills with seven
tracked skills: three clean, one merged, two clashing on the owner's edited line, one
gaining a 0755 script; acme/extras for Add from GitHub):
- a check sorts the day's updates (clean, "you edited it")
- Update all: "4 ready to apply · 2 with conflicts (skipped) · 1 flagged for review
  (skipped)"; clashing and flagged rows disabled with **Review** links; the first
  applicable row unticked; one tap; one commit holding exactly the other three; their lock
  records at the new tree, every skipped skill's file and record untouched
- a preview whose skill is changed and committed by hand before **Update** is refused in
  place ("changed since the preview … nothing changed"): no commit, the hand edit kept, a
  clean tree, the lock untouched
- a clash shows both sides (`-alpha (mine)` / `+alpha (theirs)`, one line each) with
  neither choice made; **Keep my edits** commits nothing, keeps the file and records the
  new tree in the lock, and the next check says "Current, with your edits"
- **Use the new version** commits "Update clash-b from acme/skills" with upstream's text
- Add from GitHub refuses `https://gitlab.com/…` before asking anything; a skill changed
  upstream after discovery is refused ("'checklist' changed on GitHub since you looked;
  discover again …") with no commit, no folder and the lock untouched; discovering again
  adds the new version

## Gaps
- Not driven in a browser (HTTP tests only): a file removed upstream, an edited project
  skill, rate limits and unknown repos.

## Gotchas
- After layout's merge the next check still offers it: its record is in the global lock,
  outside git and left at v1 (documents/skills.md says so).
