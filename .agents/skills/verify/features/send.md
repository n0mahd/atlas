# Send (updates)

Saved changes become a numbered update that the owner's passkey signs (decisions 0019,
0024). The UI says "update", never "release".

## Routes
- `POST /send/review` (no-JS: builds the pending update and goes to its check page)
- `GET /send/review/{id}` ("Check before sending", decision 0040)
- `GET /`
- `GET /settings`
- `POST /send/start`
- `POST /send/finish`
- `POST /delegation/start`
- `POST /delegation/finish`
- `POST /delegation/revoke`
- `GET /delegation/status`
- `GET /releases`
- `GET /memory/{name}/edit`
- `POST /memory/{name}/edit`

## Sub-features
- Send on Home when changes are waiting (Get started's "Send your first update" before the
  first update, a To review row with **Send** after it; see `home.md`), and **Send now**
  in Settings → Updates; one passkey tap signs update N.
- Send pushes Knowledge first when it has unpushed commits; public skills are never pushed.
- Save sends: with "Send on save" on, Save on an edit page saves
  and sends with the same tap (the flash says "Saved"; a send on its own says "Sent").
- Nothing new: no tap, no new update; Settings says "Your machines have every saved change".
  Nothing is new only when the newest update carries the owner's signature: after an
  update background sync's delegation signed, Send signs the same content again as the
  next number (one tap), so a machine that refused the delegated one can catch up.
- Passkey prompt closed: "The passkey prompt was closed. Try again." on Home; after a save,
  "Saved. Not on your machines yet" with a **Send** button in the flash; pressing it sends
  and the flash says "Saved" again, without the button.
- Public skills with unpushed commits: "Public skills reach your machines after you push
  them." Once the owner pushes by hand, Home counts the change and Send carries it.
- Check before sending also lists every MCP server in `mcp.toml` that is new ("New server":
  runs, env with key-like values as `••••`, agents) or changed (a diff); a removed server
  needs no look. A linked `mcp.toml`, or a command reaching the knowledge repo through a
  link, is flagged ("…so your machines will refuse it"). Rust: `distribute::tests`
  `first_send_lists_every_mcp_server_without_its_keys`, `a_changed_mcp_server_shows_its_diff`,
  `an_unchanged_mcp_toml_is_one_tap_and_a_removed_server_needs_no_look`,
  `links_in_mcp_are_flagged`.
- A key in `mcp.toml`, at HEAD or in any commit not yet pushed, stops the send before the
  push ("…so Mixtape won't push or send it"; an earlier commit asks for a rewrite), and so
  does a history git can't read. Rust: `distribute::tests`
  `an_mcp_toml_holding_a_key_is_never_pushed_or_sent`,
  `a_knowledge_history_that_cant_be_read_is_never_pushed_or_sent`.
- A server whose command is a shell or interpreter given inline code (`sh -c`, `node -e`,
  `python -c`, `perl -e`, `deno eval`, `env -C`) gets the problem mark and "Runs shell
  code: check it yourself" (Mixtape doesn't read that code). Removing `MCP.toml` in another
  case needs a look. Rust: `distribute::tests` `inline_code_is_left_to_the_owner`,
  `removing_a_case_variant_mcp_toml_needs_a_look`.
- Settings → Updates lists "Update N · date · passkey name", newest first (delegated updates show "(delegated)").
- Background sync delegation (`POST /delegation/start` with optional `{ "ttl": "24h" | "1w" | "3m" | "1y" | "never" }`, `POST /delegation/finish`, `POST /delegation/revoke`, `GET /delegation/status` with `never_expires`; Live duration saved by `POST /settings/sync-lifetime`): one passkey tap unlocks routine background syncing for the chosen lifetime (24 hours by default, or until Lock); routine UI saves (with `send_on_save` on) auto-release without another tap, while agent writes via `/gateway/mixtape` (`Mixtape-Change: mcp`) and all non-routine changes (hooks, MCP servers, key changes, project/source remote changes, non-allow-listed paths, executable/code/binary/shebang/hook-referenced files, symlinks, disallowed frontmatter/YAML features, non-restrictive `placements.toml` edits, `runs_by_itself` commands/subagents, and content-scanner-flagged files) stay queued for a passkey tap and are refused cryptographically by every client machine (`crates/mixtape-client/tests/delegation.rs`, `crates/mixtape-web/src/delegation.rs`).
- `/releases` redirects to Settings → Updates.
- The check page also opens when the update carries a new or changed file the content
  scanner flags, or that is too large to check ("Not scanned: too large"), in a
  **Flagged** section: each file with the red `!`, its path and a few words; its lines
  (where, what, why; never the secret) behind the row's expand. Send still works.

- **Sync mode** on Home (signed-in owner, once the first update is signed) and in
  Settings (`#background-sync`, which explains the first tap before then), with
  `data-sync="live"|"locked"`: an emerald LED and "Live · Xh Ym left" (Settings: "Live
  until 09:40 UTC · Xh Ym left"; or "6d 23h"; counted down by `passkey.js`), or
  "Live · no expiry" with no countdown for Never expire, with **Lock**
  (`POST /delegation/revoke`, back to its `next`), or an amber LED, "Locked" and **Go live**
  (the row's sentence names the saved Live duration: "for 1 week", "until you lock it";
  `[data-delegation-unlock][data-delegation-ttl]`: `/delegation/start` → passkey →
  `/delegation/finish`, then reload). Settings' Live sync **(i)** lists what syncs on its
  own and what always asks for a passkey, and the **Live duration** picker (`#sync-ttl`; Go
  live uses its value, before Save) has its own (i).
  The rail footer shows the same LED with Live or Locked (`a.live-pill[data-live]`, to
  Settings) on every page. Signed-out visitors see none of it.

## How to get to it (owner's view)
Home → Get started's step 4, or To review → Send. Or Settings → Updates → Send now. Or any Knowledge edit page
(Memory → a note → Edit) → Save.

## Journeys
- `e2e/journeys/distribute/review.spec.mjs`: a hook can't be sent without its check page having been shown (no challenge from `/send/start` until the page was served); a hook pushed after the page was opened is not in what machines receive, and gets its own check next time.
- Every other Send goes through the check page when it lists hooks or passkeys: the owner fixture screenshots it ("check before sending") and confirms (`autoReview` in `e2e/lib/owner.mjs`). Journeys about the page call `manualReview(page)`.
`e2e/journeys/distribute/send.spec.mjs`:
- Send on the front page pushes Knowledge and signs the next update
- Save sends: one tap saves the note and sends it
- Send with nothing new asks for no tap and adds no update
- Closing the passkey prompt sends nothing
- Public skills reach machines only after the owner pushes them
- the old Releases page leads to Settings → Updates

Also used by every other distribute journey (`sendNow` in `e2e/lib/distribute.mjs`).

## Evidence
- Screenshots: home with changes waiting / after sending, settings lists the update,
  editing a memory note / saved and sent, passkey prompt closed, saved not sent, public
  skills note.
- Side effects: the Knowledge bare remote's `main` equals the local HEAD after Send; the
  Skills bare remote is unchanged until the owner pushes; the virtual authenticator's
  sign count goes up by exactly one per send (zero for nothing new); hub log line
  `update N signed and sent`.

`e2e/journeys/distribute/background-sync.spec.mjs`:
- one tap on Home's **Go live** makes sync Live for 24 hours (Home and Settings show
  Live with the time left; Live sync's (i) opens and Escape closes it); a routine memory save then becomes the next update with
  no second tap (the virtual passkey's sign count doesn't move); **Lock** on Home
  returns to Home, locked
- a closed passkey prompt leaves it locked and says so in place
- Live duration: picking 1 week counts at once and going live without Save keeps it;
  Never expire goes Live with "no expiry" and no countdown, a routine save still sends with no
  tap, and Lock locks it

`e2e/journeys/day-in-the-life/multi-machine-day.spec.mjs` (two paired machines, real
mixtaped, sign counts checked at every step):
- two machines pair, take update 1 with one tap, and both show up to date
- one tap on Home unlocks background sync; a skill edit, the global AGENTS.md, a memory
  note brought in and a skill turned off for Claude Code each become a delegation-signed
  update with no tap and apply on workstation while laptop stays off
- a new hook (Hook editor) doesn't sync on its own: Check before sending, nothing pushed
  before the tap, then one tap and an owner-signed update
- Lock: the next routine save asks for the passkey, and that update carries
  `delegations_not_before`, which workstation and later laptop keep
- laptop comes back six updates behind, catches up in one run and keeps its hand edit to
  Mixtape's copy in `~/.local/state/mixtape-client/replaced` ("Kept 1 local edit")
- machines that missed an owner-signed hook change are handed it first (never the
  delegated update after it on its own word) and one run takes both, with no tap; then
  background sync carries on. The "Needs an update signed with your passkey" note and Send
  signing the same content again (decision 0083) remain for an expired delegation, covered
  by `views::paired` and `distribute` tests, not a journey

## Gaps
- The note a send carries (`SignOptions.note`, e.g. the public-skills note or a source
  left out) is shown only when there is nothing else to send: `passkey.js` ignores it on a
  real send, so the owner never sees it then. Not asserted as a bug; noted.
- Send now with nothing new still lands on `?flash=sent` ("Sent"), which reads as if
  something was sent. The journey asserts no update and no tap.
- Two tabs sending at once (one pending update per hub) isn't driven.

## Gotchas
- A first update lists every hook, so after a worker restarts (a failed test gives a fresh world) the next Send shows the check page again.
- Hook scripts must be committed executable (`git update-index --chmod=+x`), or mixtaped skips them and the page flags them; `seed.mjs` commits `*.sh` as 0755.
- With nothing new, Send now answers "Your machines already have everything." in place, with no navigation.
- The hub reuses a read of the store for 3 s; after a commit made by hand outside Mixtape,
  wait 3 s before expecting Home's "N changes" count to move (Send itself invalidates).
- `auth.refuse()` must be undone in a `finally`, or every later tap in the worker fails.
- Update numbers are shared by every test in a file (one world per worker): read the count
  from Settings first instead of assuming update 1.
