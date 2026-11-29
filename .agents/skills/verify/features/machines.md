# Machines (pairing, install, SSH, unpair, status, CLI)

The owner pairs machines with one-time codes, installs atlasd with one line or over SSH,
watches what each machine reports, and manages machines from a workstation CLI
(decisions 0019, 0025, 0031).

## Routes
- `GET /machines`
- `GET /machines/list` (the list polls itself every 10 s)
- `POST /machines/pair`
- `POST /machines/pair/ssh`
- `POST /machines/add`
- `POST /machines/forget`
- `POST /machines/{id}/remove`
- `GET /install`
- `GET /install/{name}`
- `POST /api/pair`
- `POST /settings/tokens`
- `POST /settings/tokens/{id}/remove`
- `GET /api/admin/machines`
- `POST /api/admin/machines`
- `DELETE /api/admin/machines/{target}`
- `POST /api/admin/pair-code`

## Sub-features
- **Add a machine**: one **Add a machine** button issues a one-time code (15 minutes) and
  shows `curl -fsSL <hub>/install | sh -s -- <code>` with Copy, plus a closed **Other ways**
  row holding `ssh <target> '<command>'` (with Copy) and the install-over-SSH form. A code
  works once; a wrong hub address is refused before the code is spent. Without atlasd builds
  in `<state>/dist/`, the page says so and offers no command.
- **Forget / remove**: removing a machine from its row opens a plain form confirmation
  (`confirm=1`) before forgetting the machine and unpairing its clients. Tracking a machine
  before pairing remains available through the CLI and `POST /machines/add`.
- **Unpair** a client (labelled **Unpair**, with confirmation): its token stops working; its files stay.
- **Status**: the title count pluralises ("1 machine" vs "N machines"); per machine "N paired",
  per client "Update N, up to date · seen just now" or "Update N, 1 behind", problems it
  reported, one line "Kept N local edits" (its title says where atlasd keeps them and to
  make the change in Atlas) for a week after atlasd last kept one, and one row per harness present
  (skills from Atlas / outside, instructions linked or imported, hooks, subagents). Only
  agents are listed: T3 Code and Herdr, which host agents, never show as rows or under
  "Not set up here". Before a machine has applied its first update,
  agent rows show outside skills and separate/missing instructions in normal ink, not warn.
- **Install script** `GET /install`: once pairing succeeded it stops an earlier install's
  timer or launchd agent (a failed download or pairing leaves it running); then it prints the first run's plan (`atlasd run --dry-run`);
  when `/dev/tty` can be opened it asks "Apply this now, and keep this machine up
  to date from here on? [Y/n]" once (read from `/dev/tty`), and "n" leaves atlasd paired
  with the timer or agent not started (on macOS its plist goes to
  `~/.local/share/atlas/atlasd.plist`, not `~/Library/LaunchAgents`, and an earlier one there
  is removed); stopped part way after pairing (Ctrl-C, a hang-up), it starts an earlier timer or
  agent again and says so (or that it couldn't), and names a plist that would start atlasd
  at the next login; without a terminal (SSH, the journeys) it applies
  as before. The hub's address and each build's SHA-256 are filled in;
  `/install/atlasd-linux-<arch>` (GET) serves `<state>/dist/atlasd-linux-<arch>`; no build
  yet → "This hub has no atlasd builds to hand out yet."; other names 404.
- **Install over SSH** from **Other ways** on the page and `atlas-hub add-machine`: fresh
  code, `ssh -o BatchMode=yes -o ConnectTimeout=10 -o StrictHostKeyChecking=accept-new --
  <target> "<command>"`; failures open **Other ways** automatically keeping the typed
  address, explain themselves in plain words with the output's tail, and offer the command
  to run by hand; bad addresses never reach ssh.
- **CLI**: Settings → CLI tokens (shown once; revocable) or `atlas-hub token <name>`;
  `atlasd auth`, `atlasd machines [list|track|remove|add]`, `atlasd pair-code`.

## How to get to it (owner's view)
Front page → V Machines. CLI tokens: Settings (top right) → III CLI tokens.

## Journeys
- `e2e/journeys/distribute/machines.spec.mjs`: `The open Machines page picks up a newly paired machine without a reload`.
- `e2e/journeys/distribute/machines.spec.mjs`: Add a machine shows one install command
  that works once (Other ways closed until opened: the `ssh you@machine '…'` variant and
  the SSH form) · Removing a machine asks first, then forgets it · Unpair a client: its
  token stops working (after its confirmation) · T3 Code and Herdr host agents but aren't
  listed as agents · Removing a paired machine also unpairs its clients
- `e2e/journeys/distribute/install.spec.mjs`: before a build is published, /install says so ·
  the script carries the hub's address and the build's checksum · running the script
  installs, pairs and sets up the timer on a fresh machine
- `e2e/journeys/distribute/ssh.spec.mjs`: Install over SSH from the Machines page (Add a
  machine → Other ways) · A failed SSH install explains itself and offers the command to
  run by hand · atlas-hub add-machine installs over SSH from the hub's terminal
- `e2e/journeys/distribute/cli.spec.mjs`: a CLI token from Settings drives atlasd machines
  and pair-code · atlasd machines add installs over the workstation's own ssh · the admin
  API refuses calls without a CLI token
- Status and drift: `atlasd.spec.mjs` (laptop one update behind, then up to date).

## Evidence
- Screenshots: machines before pairing, pairing command (and with other ways open), two
  machines paired, laptop remove asked / forgotten, spare paired / unpair asked /
  unpaired, installed over ssh, ssh install failed, bad ssh address refused, cli token created / revoked, machines: fresh
  installed by the script.
- Files on the fake machine: `~/.local/bin/atlasd` (mode 755, same SHA-256 as the build),
  `~/.config/atlas/client.toml` (mode 600, `machine`, `hub`, `adopt`),
  `~/.config/systemd/user/atlasd.{service,timer}` equal to `deploy/`, the shim logs
  `.fake-systemctl.log` / `.fake-loginctl.log`; `<world>/ssh.log` with the exact ssh argv.

## Gaps
- The install script calls `systemctl --user` and `loginctl enable-linger`; they are shims
  that only record their arguments, so the timer and the first `atlasd.service` start
  never run for real. The journey runs `~/.local/bin/atlasd run` by hand instead.
- The script can't name the machine; atlasd pairs under the hostname. The fake machine gets
  its name from a private UTS namespace (`unshare -r -u`); without unprivileged user
  namespaces the SSH and install journeys can't name machines.
- Real SSH (keys, Tailscale SSH, host-key prompts, the 3-minute limit) isn't driven: `ssh`
  is a fake that runs the command locally.
- Only the build for this machine's architecture is published and checked.
- Reloading Settings right after creating a CLI token resubmits the POST (no redirect after
  it), which would create a second token; the journey navigates instead.

- `POST /machines/add` (track a machine by name from the page) has no form on the page any
  more; tracking is driven through `atlasd machines track` in `cli.spec.mjs`, and the
  route only by the hub's HTTP tests. The hub-name and bad-name refusals on the page
  aren't driven.

## Gotchas
- The SSH form and the ssh variant only exist after **Add a machine** (or a failed SSH
  install): they live in the closed **Other ways** row, so open its summary first.
- Remove and Unpair are `<details class="confirm-remove">`: the labelled **Remove** /
  **Unpair** summary (named "Remove <machine>" / "Unpair <user> on <machine>") opens a box
  whose own **Remove** / **Unpair** button posts.
- `machine().atlasd(...)` in `world.mjs` is synchronous and blocks the event loop the proxy
  runs on: any atlasd command that talks to the hub then times out ("error sending request").
  Use the async `atlasd(m, args)` in `e2e/lib/distribute.mjs`. Same for running the install
  script or `atlas-hub add-machine` (they curl the proxy).
- Write fake executables with `writeExecutable` (a separate `sh` writes them) to avoid
  ETXTBSY, as in commit 9ff1304.
- The fake ssh needs the machine folder `<world>/machines/<host>` to exist (call
  `machine(world, host)` first); otherwise it answers like an unknown host (exit 255).
- An unpaired client's `atlasd run` says "couldn't reach the hub (the hub answered 401
  Unauthorized: Unknown client token.)" and exits 0.
