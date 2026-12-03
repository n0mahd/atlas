# Skill updates

Skills installed with `npx skills` (a `skills-lock.json` entry) are checked against their
GitHub source and updated in place (documents/skills.md).

## Routes
- `GET /skills/updates`
- `POST /skills/updates/check`
- `GET /skills/{home}/{name}/update`
- `POST /skills/{home}/{name}/update`

## Sub-features
- **Check for updates**: one check at a time over every source; a page after a check asks
  GitHub nothing.
- Per skill: unedited skills update; edited ones merge; a clash is shown and nothing is
  written. The lock entry moves to the new folder hash; an execute-bit change counts.
- Project locks are written; locks outside Mixtape are left alone.
- Rate limits say when to try again; redirects stay on the API's origin; a folder hash
  that doesn't add up is refused. A passkey session is needed.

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

## Gaps
- Not driven in a browser (HTTP tests only): a clash and its choice, "Keeps yours", a file
  removed upstream, an edited project skill, a refusal after the folder changed since the
  preview, rate limits and unknown repos.

## Gotchas
- After layout's merge the next check still offers it: its record is in the global lock,
  outside git and left at v1 (documents/skills.md says so).
