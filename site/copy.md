# Mixtape landing page copy

Target: the public landing page at `https://mixtapeai.dev/` (the Worker `mixtape-site` in
`wrangler.jsonc` serves `mixtapeai.dev` and `www.mixtapeai.dev`; the canonical URL is the bare
domain). Brand spec: `documents/design.md`.

## Voice

Plain, short and confident. Say what Mixtape does in ordinary words a non-technical owner
would use: changes reach machines as "updates", never "releases". No hype words (*seamless,
supercharge, unlock, effortless, magic*), no exclamation marks. A light music nod is welcome
("on the tape", "one mix", "record once, play everywhere") but at most one per section, and
never in place of saying what something does.

The retro style lives in the hero (emblem, `MIXTAPE` wordmark in Alfa Slab One, the red
tagline, faint scanlines) and in the five stripes. Everything else is calm Inter on a dark
ground. All caps only for the wordmark and the tagline.

---

## Metadata

- **Title tag:** `Mixtape: configure your AI agents once for every machine`
- **Meta description:** `Mixtape keeps your agents' skills, instructions, memory, hooks and MCP servers in one git repo on your own hub, and carries them to every agent on every machine.`
- **Sharing:** canonical and `og:url` `https://mixtapeai.dev/`; `og:image` `https://mixtapeai.dev/logo-512.png`
  (the emblem, 512×512) with a `summary` Twitter card.

## 1. Hero

- **Wordmark:** `MIXTAPE`
- **Tagline:** `RECORD ONCE · PLAY EVERYWHERE`
- **Lede:** `Mixtape keeps your AI agents' skills, instructions, memory, hooks and MCP servers in one git repo on your own hub, and carries them to every agent on every machine.`
- **Buttons:** `View on GitHub` (with the live star count), `How it works` (jumps to the section)

## 2. On the tape (the five stripes)

- **Heading:** `Five things every agent needs`
- **Intro:** `Each has its own stripe on the cassette. Mixtape keeps one copy of each and writes it into every agent's own files.`
- Rows, in stripe order (colours from `documents/design.md`):
  1. **Skills** (red): `The playbooks an agent loads for a task, such as reviewing a pull request.`
  2. **Instructions** (orange): `The standing rules each agent reads first, such as AGENTS.md and CLAUDE.md.`
  3. **Memory** (amber): `What your agents have learned about you and your projects, kept between sessions.`
  4. **Hooks** (green): `Commands that run at set moments, such as a session starting, with the scripts they call.`
  5. **MCP servers** (cyan): `The tools your agents connect to. Their keys stay in the hub's keystore, never in git.`

## 3. The difference

- **Heading:** `Copies drift. One source doesn't.`
- **Before:** `Without Mixtape` · `skill: review-pr` · caption `Seven copies, five versions, eight gaps.`
- **After:** `With Mixtape` · `skill: review-pr` · caption `One source, current everywhere.`
- Grid: columns Laptop, Desktop, Server; rows Claude Code, Codex, OpenCode, Pi, Antigravity.
  Before has mixed versions (`v4`, `v3`, `v2`, `v1`, `edited`) and 8 gaps; after is `v4` in all 15 cells.

## 4. How it works

- **Heading:** `Record once, play everywhere`
- **01 Edit:** `Change anything in one web app on your own hub. Every save is a git commit.`
- **02 Sign:** `One passkey tap approves each update before it leaves the hub.`
- **03 Play:** `Each machine pulls the update and writes it into its agents' own files.`

## 5. Guarantees

- **Heading:** `Safe to leave running`
- **Works offline:** `Agents read local copies. If the hub is down, nothing stops.`
- **Only its own entries:** `Mixtape changes the entries it manages. Your hand edits stay.`
- **No secrets in git:** `MCP keys live in the hub's keystore.`
- **Plain files:** `Markdown and TOML in git. Every change can be undone.`

## 6. Works with

- **Heading:** `One mix, every agent`
- Claude Code, Codex, OpenCode, Pi, Antigravity, T3 Code, Conductor, Grok Build, Amp, Muse,
  Herdr, and more.

## 7. Status and footer

- **Status:** `Early software by one developer. It works day to day; expect changes between versions.`
- **Footer:** cassette mark, `MIXTAPE`, `Open source under the MIT licence. Source on GitHub`
